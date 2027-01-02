//! What `view3d` has for the crates below `openarchistudio-drawing`, which holds the rest of it.

use crate::geom;
use crate::geom::P2;
use crate::graphics::Look;
use crate::model::Element;
use crate::model::Id;
use crate::model::Model;
use crate::paint;
use crate::render::Rgb;
use crate::stairs;
use crate::walls;
use crate::walls::Axis;
use crate::walls::Plane;
pub use openarchistudio_parametric::view3d::*;
use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::collections::HashMap;
use std::collections::HashSet;
use std::sync::OnceLock;

pub mod again;
pub mod parts;
use crate::model_options::{PartDetail, Parts};
pub use again::Kept;
pub use again::Made as MadeAgain;
pub use again::Reach;
pub use again::draws;
pub use again::made_again;
pub use again::made_again_of;

pub mod background;

pub mod document;

// Tests turn the pool off, on their own thread, to compare a picture drawn on every core with one drawn on one.
#[cfg(any(test, feature = "oracles"))]
thread_local! {
    pub static SERIAL_RENDERING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Shared CPU rendering workers, bounded so background work leaves input and I/O capacity.
pub fn render_pool() -> Option<&'static rayon::ThreadPool> {
    #[cfg(any(test, feature = "oracles"))]
    if SERIAL_RENDERING.with(|serial| serial.get()) {
        return None;
    }
    static POOL: OnceLock<Option<rayon::ThreadPool>> = OnceLock::new();
    POOL.get_or_init(|| {
        let n = std::thread::available_parallelism().map_or(1, usize::from).saturating_sub(1).clamp(1, 8);
        rayon::ThreadPoolBuilder::new().num_threads(n).thread_name(|n| format!("openarchistudio-render-{n}")).build().ok()
    })
    .as_ref()
}

/// Revit's default 3D view looks from the south-east, from above.
pub const AZIMUTH: f64 = -45.0;

pub const ELEVATION: f64 = 30.0;

/// The largest picture, in px a side.
pub const MAX_SIDE: u32 = 4096;

pub const WALL: Rgb = Rgb(236, 236, 232);

const SLAB: Rgb = Rgb(214, 214, 210);

/// A stair's headroom, the room clear over it, seen through.
const HEADROOM: Rgb = Rgb(110, 165, 230);

const DOOR: Rgb = Rgb(198, 168, 128);

const GLASS: Rgb = Rgb(166, 200, 228);

const ROOF: Rgb = Rgb(176, 118, 96);

const CEILING: Rgb = Rgb(244, 242, 236);

const MASS: Rgb = Rgb(158, 190, 224);

const RAIL: Rgb = Rgb(120, 122, 128);

/// A beam, a footing, a structural column made of nothing the library has.
pub const STRUCTURE: Rgb = Rgb(182, 184, 190);

/// Steel, darker than the concrete round it.
const REBAR: Rgb = Rgb(92, 96, 104);

/// A component's form made of nothing the library has.
const COMPONENT: Rgb = Rgb(214, 204, 188);

/// How a 3D view draws its edges and shadows, as Revit's Graphic Display Options: the lines where its surfaces meet (in
/// Shaded; Hidden Line always draws them), a silhouette `silhouette` px wide round what stands in front of what is further off
/// or of nothing (0 for none), and ambient shadows, the soft dark where faces meet inside a corner.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DisplayOptions {
    #[serde(default = "shown")]
    pub edges: bool,
    #[serde(default, skip_serializing_if = "is_none")]
    pub silhouette: u32,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub ambient_shadows: bool,
    /// Eye-dome lighting: a scan's points shaded where they lie behind their neighbours on the screen, so its edges read without
    /// normals (Boucheny's, as Potree and CloudCompare draw it). On unless turned off, as theirs is: a file says so only when off.
    #[serde(default = "shown", skip_serializing_if = "is_shown")]
    pub eye_dome: bool,
}

fn shown() -> bool {
    true
}

fn is_shown(on: &bool) -> bool {
    *on
}

fn is_none(px: &u32) -> bool {
    *px == 0
}

impl Default for DisplayOptions {
    fn default() -> DisplayOptions {
        DisplayOptions { edges: true, silhouette: 0, ambient_shadows: false, eye_dome: true }
    }
}

impl DisplayOptions {
    pub fn is_default(&self) -> bool {
        *self == DisplayOptions::default()
    }
}

/// The widest silhouette, px.
pub const MAX_SILHOUETTE: u32 = 10;

/// A triangle of an element's surface; on a curved one, which (its element's, and which of its
/// curved surfaces: a wall's outside or inside, a component's by its first triangle's place in the
/// scene), so the facets read as one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tri {
    pub p: [P3; 3],
    pub owner: Id,
    pub color: Rgb,
    /// The skin of its material ([`skin`]): in the low 22 bits the surface, one more than where the material
    /// is in the library, 0 for none; in the next 2 the part of a curtain wall it is of ([`part_of`]), 0 for none; in the high
    /// 8, how see-through the material is, percent.
    pub tex: u32,
    pub curve: Option<(Id, usize)>,
    /// The flat face of its element's mesh it is a triangle of, as `facets` numbers one; none on a curved surface, which
    /// `curve` names, and none where the mesh gave it no face. Two faces in one plane are two, so what a pick and a work plane
    /// take is the face clicked, not every triangle lying level with it.
    pub face: Option<u32>,
    /// Its form's visibility, component axis and solar shadows ([`crate::object::visibility::Shadow::packed`]).
    /// Zero means visible in every view with the usual shadow settings.
    pub vis: u32,
    /// Low byte: the visibility tag (stair or railing). The two over it
    /// identify separate panes of a glazed door, the highest a shell's layer.
    /// Zero means the whole element.
    pub part: u32,
}

impl Default for Tri {
    fn default() -> Tri {
        Tri { p: [[0.0; 3]; 3], owner: 0, color: Rgb(0, 0, 0), tex: 0, curve: None, face: None, vis: 0, part: 0 }
    }
}

/// The bits of a skin that select the material and its optional texture.
pub(crate) const TEXTURE: u32 = 0x003f_ffff;

/// The bits of a skin that say which part of a curtain wall it is on, so a view hides and paints panels and mullions apart
/// though the triangle's owner is their wall, at no cost to a triangle's size.
pub const PART: u32 = 0x00c0_0000;

const PANEL: u32 = 0x0040_0000;

const MULLION: u32 = 0x0080_0000;

/// The part of a curtain wall a skin is on, if any.
fn part_of(tex: u32) -> Option<crate::curtain::PartKind> {
    match tex & PART {
        PANEL => Some(crate::curtain::PartKind::Panel),
        MULLION => Some(crate::curtain::PartKind::Mullion),
        _ => None,
    }
}

impl Tri {
    pub fn pane(&self) -> u32 {
        self.part >> 8 & 0xffff
    }

    /// The material slot, shared with the texture sampler. Untextured surfaces have an empty sampler.
    pub fn texture(&self) -> u32 {
        self.tex & TEXTURE
    }

    /// How see-through its material makes it, percent.
    pub fn clearness(&self) -> u8 {
        (self.tex >> 24).min(100) as u8
    }

    /// How see-through it is in `look`: as much as its material, or the view makes it, whichever is more. A view's own
    /// override counts only where it changes the picture.
    pub fn alpha(&self, look: &Look) -> u8 {
        let view = if look.is_plain() { 0 } else { look.transparency_of(self.curtain_part(), self.owner) };
        self.clearness().max(view)
    }

    /// The part of a curtain wall it is of, if any.
    pub fn curtain_part(&self) -> Option<crate::curtain::PartKind> {
        part_of(self.tex)
    }

    /// Whether `look` draws it: its element and the part of it it is (a stair's, by its tag), and if it's a curtain wall's
    /// part, that part.
    pub fn seen_in(&self, look: &Look) -> bool {
        look.shows_part(self.owner, self.part as u8)
            && look.forms_show(self.vis, false)
            && self.curtain_part().is_none_or(|k| look.shows_curtain_part(k))
    }

    /// The colour `look` shades it in.
    pub fn surface(&self, look: &Look) -> Rgb {
        look.surface_of(self.curtain_part(), self.owner, self.color)
    }

    /// The colour of its edges in `look`.
    pub fn edge(&self, look: &Look, base: Rgb) -> Rgb {
        look.edge_of(self.curtain_part(), self.owner, base)
    }
}

/// A wall's plan frame: its start, along it, and square to it.
#[derive(Clone, Copy, PartialEq)]
pub struct Frame {
    pub o: P2,
    pub u: P2,
    pub n: P2,
}

impl Frame {
    /// A box from `a.0` to `a.1` along, `c.0` to `c.1` across and `z.0` to `z.1` up.
    pub fn cuboid(&self, out: &mut Vec<Tri>, owner: Id, (color, tex): (Rgb, u32), a: (f64, f64), c: (f64, f64), z: (f64, f64)) {
        let at = |a: f64, c: f64, z: f64| {
            let p = self.o + self.u * a + self.n * c;
            [p.0, p.1, z]
        };
        let v = [
            at(a.0, c.0, z.0),
            at(a.1, c.0, z.0),
            at(a.1, c.1, z.0),
            at(a.0, c.1, z.0),
            at(a.0, c.0, z.1),
            at(a.1, c.0, z.1),
            at(a.1, c.1, z.1),
            at(a.0, c.1, z.1),
        ];
        // The lower face points down. Its winding determines where an
        // upward sweep first meets the solid.
        for [i, j, k, l] in [[0, 3, 2, 1], [4, 5, 6, 7], [0, 1, 5, 4], [1, 2, 6, 5], [2, 3, 7, 6], [3, 0, 4, 7]] {
            out.push(Tri { p: [v[i], v[j], v[k]], owner, color, tex, curve: None, face: None, vis: 0, part: 0 });
            out.push(Tri { p: [v[i], v[k], v[l]], owner, color, tex, curve: None, face: None, vis: 0, part: 0 });
        }
    }
}

/// A solid of the model: a box (a door's leaf, a window's glass, a stair's step); a slab: a flat
/// face, level or sloped, and what lies up to `rise` mm above it (a floor, a column, a roof's
/// slope); a prism: a ring in plan from one plane up to another (a wall's part; of a curved wall,
/// with its centre and its centre line's radius, its faces being one surface each); or triangles
/// (a component's form, which sections show and don't cut; a round run's tube, convex, which they do, as `cut` says): a round
/// one's sides, past `caps`, are one curved surface; any other's facets that turn little where they meet are ([`facets`]). A
/// `shared` round one's sides are one surface with the sides of its owner's other shared meshes: a lofted curved wall's faces,
/// each strip of it a piece of its own, shade and edge as one, as an upright curved wall's do.
#[derive(Clone, PartialEq)]
pub enum Solid {
    Box { owner: Id, color: Rgb, tex: u32, frame: Frame, a: (f64, f64), c: (f64, f64), z: (f64, f64) },
    Slab { owner: Id, color: Rgb, tex: u32, face: Vec<P3>, rise: f64 },
    Prism { owner: Id, color: Rgb, tex: u32, ring: Vec<P2>, bottom: Plane, top: Plane, curve: Option<(P2, f64)>, part: u32, vis: u32 },
    Mesh { owner: Id, color: Rgb, tex: u32, tris: Vec<[P3; 3]>, caps: usize, round: bool, shared: bool, cut: bool, vis: u32, part: u32 },
}

/// A level slab: `ring` from `z.0` up to `z.1`.
/// The plane through three points with their heights; none when they're in a line in plan.
fn plane3((a, za): (P2, f64), (b, zb): (P2, f64), (c, zc): (P2, f64)) -> Option<Plane> {
    let (u, v) = (b - a, c - a);
    let den = u.cross(v);
    if den.abs() < 1e-9 {
        return None;
    }
    let (du, dv) = (zb - za, zc - za);
    // g · u = du, g · v = dv.
    let g = P2((du * v.1 - dv * u.1) / den, (dv * u.0 - du * v.0) / den);
    Some(Plane { z: za - g.dot(a), g })
}

fn slab(owner: Id, color: Rgb, ring: &[P2], z: (f64, f64)) -> Solid {
    Solid::Slab { owner, color, tex: 0, face: ring.iter().map(|p| [p.0, p.1, z.0]).collect(), rise: z.1 - z.0 }
}

/// The triangles of the box through `c`, its corners counter-clockwise: four at its bottom, then four at its top.
pub(crate) fn box_triangles(c: &[P3; 8]) -> Vec<[P3; 3]> {
    let quad = |a: usize, b: usize, e: usize, d: usize| [[c[a], c[b], c[e]], [c[a], c[e], c[d]]];
    let faces = [quad(0, 3, 2, 1), quad(4, 5, 6, 7), quad(0, 1, 5, 4), quad(1, 2, 6, 5), quad(2, 3, 7, 6), quad(3, 0, 4, 7)];
    faces.into_iter().flatten().collect()
}

/// A framing system's box in the model: its host's, its path's, its members', or its own `at` point. None where it has
/// nothing to place it by.
fn system_box(m: &Model, sys: &crate::model::FramingSystem) -> Option<([f64; 3], [f64; 3])> {
    if sys.envelope.is_some() || sys.outline.is_some() {
        return m.framing_system_box(sys);
    }
    let mut pts: Vec<P3> = Vec::new();
    let mut z: Option<(f64, f64)> = None;
    if let Some(host) = sys.host.and_then(|g| m.elements.id(g)) {
        match m.elements.get(host) {
            Some(Element::Wall(w)) => {
                let ring = walls::outline(m, host);
                pts.extend(ring.iter().map(|q| [q.0, q.1, m.base_z(w)]));
                pts.extend(ring.iter().map(|q| [q.0, q.1, m.top_z(w)]));
            }
            Some(Element::Floor(f)) => {
                z = Some((m.elevation(f.level), m.elevation(f.level) + m.types.floor.get(&f.type_name).map_or(0.0, |t| t.thickness)));
                pts.extend(f.boundary.iter().map(|q| [q.0, q.1, 0.0]));
            }
            Some(Element::Roof(r)) => {
                z = Some((m.elevation(r.level), m.elevation(r.level) + m.types.roof.get(&r.type_name).map_or(0.0, |t| t.thickness)));
                pts.extend(m.roof_outline(r).iter().map(|q| [q.0, q.1, 0.0]));
            }
            Some(Element::Ceiling(c)) => {
                z = Some((m.elevation(c.level) + c.offset, m.elevation(c.level) + c.offset));
                pts.extend(c.boundary.iter().map(|q| [q.0, q.1, 0.0]));
            }
            _ => {}
        }
    }
    if pts.is_empty()
        && let Some([a, b]) = sys.path
    {
        z = Some((0.0, 300.0));
        pts = vec![[a.0, a.1, 0.0], [b.0, b.1, 0.0]];
    }
    if pts.is_empty() {
        for g in &sys.members {
            if let Some(Element::FramingMember(mb)) = m.elements.get(*g) {
                pts.extend(mb.corners());
            }
        }
    }
    if pts.is_empty() {
        let [x, y] = sys.at.unwrap_or([0.0, 0.0]);
        z = Some((0.0, 300.0));
        let at = P2(x, y);
        pts.extend(
            [at + P2(-300.0, -300.0), at + P2(300.0, -300.0), at + P2(300.0, 300.0), at + P2(-300.0, 300.0)]
                .into_iter()
                .map(|q| [q.0, q.1, 0.0]),
        );
    }
    let first = *pts.first()?;
    let (mut lo, mut hi) = (first, first);
    for p in &pts {
        for i in 0..3 {
            lo[i] = lo[i].min(p[i]);
            hi[i] = hi[i].max(p[i]);
        }
    }
    if let Some((bottom, top)) = z {
        lo[2] = lo[2].min(bottom);
        hi[2] = hi[2].max(top);
    }
    // A point or a line still needs a box a person can see: at least a hand's width each way.
    for i in 0..3 {
        if hi[i] - lo[i] < 100.0 {
            let mid = (lo[i] + hi[i]) / 2.0;
            lo[i] = mid - 50.0;
            hi[i] = mid + 50.0;
        }
    }
    Some((lo, hi))
}

/// The triangles of a framing system's contour: thin rods along the dashed box through `lo` and `hi`.
fn system_solids(m: &Model, owner: Id, sys: &crate::model::FramingSystem) -> Vec<Solid> {
    let Some((lo, hi)) = system_box(m, sys) else { return Vec::new() };
    let color = Rgb(72, 120, 190);
    let mut tris = Vec::new();
    let corners = [
        [lo[0], lo[1], lo[2]],
        [hi[0], lo[1], lo[2]],
        [hi[0], hi[1], lo[2]],
        [lo[0], hi[1], lo[2]],
        [lo[0], lo[1], hi[2]],
        [hi[0], lo[1], hi[2]],
        [hi[0], hi[1], hi[2]],
        [lo[0], hi[1], hi[2]],
    ];
    for (a, b) in [(0, 1), (1, 2), (2, 3), (3, 0), (4, 5), (5, 6), (6, 7), (7, 4), (0, 4), (1, 5), (2, 6), (3, 7)] {
        let (a, b) = (corners[a], corners[b]);
        // Four dashes an edge, each with a gap after it.
        for k in 0..4 {
            let t0 = k as f64 / 4.0;
            let t1 = t0 + 0.6 / 4.0;
            let p = std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t0);
            let q = std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t1);
            tris.extend(rod_triangles(p, q, 7.0));
        }
    }
    vec![Solid::Mesh { owner, color, tex: 0, tris, caps: 0, round: false, shared: false, cut: false, vis: 0, part: 0 }]
}

/// A square rod of radius `r` between two points, as triangles.
fn rod_triangles(a: P3, b: P3, r: f64) -> Vec<[P3; 3]> {
    let axis = unit(sub(b, a));
    let up = if axis[2].abs() > 0.9 { [0.0, 1.0, 0.0] } else { [0.0, 0.0, 1.0] };
    let w = unit(cross(up, axis));
    let d = cross(axis, w);
    let mut c = [[0.0; 3]; 8];
    for (i, p) in [a, b].into_iter().enumerate() {
        for (k, (sw, sd)) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)].into_iter().enumerate() {
            c[i * 4 + k] =
                [p[0] + w[0] * r * sw + d[0] * r * sd, p[1] + w[1] * r * sw + d[1] * r * sd, p[2] + w[2] * r * sw + d[2] * r * sd];
        }
    }
    box_triangles(&c)
}

fn plan(face: &[P3]) -> Vec<P2> {
    face.iter().map(|p| P2(p[0], p[1])).collect()
}

impl Solid {
    pub fn owner(&self) -> Id {
        match self {
            Solid::Box { owner, .. } | Solid::Slab { owner, .. } | Solid::Prism { owner, .. } | Solid::Mesh { owner, .. } => *owner,
        }
    }

    /// Its triangles, as the scene would take them.
    pub fn triangles(&self) -> Vec<[P3; 3]> {
        let mut made = Vec::new();
        self.tris(&mut made);
        made.into_iter().map(|t| t.p).collect()
    }

    pub fn pane(&self) -> u32 {
        self.part() >> 8 & 0xffff
    }

    /// Which of its type's layers it is, where it is one on its own: a shell's.
    pub fn layer(&self) -> Option<usize> {
        (self.part() >> 24).checked_sub(1).map(|k| k as usize)
    }

    /// The low byte holds the view visibility tag.
    pub(crate) fn part(&self) -> u32 {
        match self {
            Solid::Prism { part, .. } | Solid::Mesh { part, .. } => *part,
            _ => 0,
        }
    }

    /// Whether `look` draws it: its element, and if it's a curtain wall's part, that part.
    pub fn seen_in(&self, look: &Look) -> bool {
        let (Solid::Box { tex, .. } | Solid::Slab { tex, .. } | Solid::Prism { tex, .. } | Solid::Mesh { tex, .. }) = self;
        look.shows_part(self.owner(), self.part() as u8) && part_of(*tex).is_none_or(|k| look.shows_curtain_part(k))
    }

    #[cfg(any(test, feature = "oracles"))]
    pub fn color(&self) -> Rgb {
        match self {
            Solid::Box { color, .. } | Solid::Slab { color, .. } | Solid::Prism { color, .. } | Solid::Mesh { color, .. } => *color,
        }
    }

    /// Its form's Visibility Settings, packed ([`crate::object::visibility::packed`]), or a framed wall's piece's mark
    /// ([`crate::object::visibility::MEMBER`], `FRAMED`): 0 for anything drawn in every view.
    pub fn vis(&self) -> u32 {
        match self {
            Solid::Mesh { vis, .. } | Solid::Prism { vis, .. } => *vis,
            _ => 0,
        }
    }

    /// From its bottom to its top.
    pub fn heights(&self) -> (f64, f64) {
        match self {
            Solid::Box { z, .. } => *z,
            Solid::Slab { face, rise, .. } => {
                let (lo, hi) = face.iter().fold((f64::MAX, f64::MIN), |(lo, hi), p| (lo.min(p[2]), hi.max(p[2])));
                (lo, hi + rise)
            }
            Solid::Prism { ring, bottom, top, .. } => {
                ring.iter().fold((f64::MAX, f64::MIN), |(lo, hi), q| (lo.min(bottom.at(*q)), hi.max(top.at(*q))))
            }
            Solid::Mesh { tris, .. } => tris.iter().flatten().fold((f64::MAX, f64::MIN), |(lo, hi), p| (lo.min(p[2]), hi.max(p[2]))),
        }
    }

    /// Its bottom and top over plan point `q`.
    pub fn z_at(&self, q: P2) -> (f64, f64) {
        match self {
            Solid::Box { z, .. } => *z,
            Solid::Slab { face, rise, .. } => {
                // The face's plane, by Newell's normal, over `q`.
                let n = face.iter().zip(face.iter().cycle().skip(1)).fold([0.0; 3], |n, (a, b)| add(n, cross(*a, *b)));
                let o = face.first().copied().unwrap_or_default();
                let z = if n[2].abs() > 1e-9 { o[2] - (n[0] * (q.0 - o[0]) + n[1] * (q.1 - o[1])) / n[2] } else { o[2] };
                (z, z + rise)
            }
            Solid::Prism { bottom, top, .. } => (bottom.at(q), top.at(q)),
            // Its triangles' heights over `q`, lowest and highest; off it, all of it.
            Solid::Mesh { tris, .. } => {
                let zs = tris.iter().filter_map(|[a, b, c]| {
                    let (pa, pb, pc) = (P2(a[0], a[1]), P2(b[0], b[1]), P2(c[0], c[1]));
                    let det = (pb - pa).cross(pc - pa);
                    if det.abs() < 1e-9 {
                        return None;
                    }
                    let (u, v) = ((q - pa).cross(pc - pa) / det, (pb - pa).cross(q - pa) / det);
                    (u >= 0.0 && v >= 0.0 && u + v <= 1.0).then(|| a[2] + u * (b[2] - a[2]) + v * (c[2] - a[2]))
                });
                let (lo, hi) = zs.fold((f64::MAX, f64::MIN), |(lo, hi), z| (lo.min(z), hi.max(z)));
                if lo <= hi { (lo, hi) } else { self.heights() }
            }
        }
    }

    /// Whether plan point `q` lies within its footprint.
    pub fn over(&self, q: P2) -> bool {
        match self {
            Solid::Box { frame, a, c, .. } => {
                let (s, t) = ((q - frame.o).dot(frame.u), (q - frame.o).dot(frame.n));
                (a.0..=a.1).contains(&s) && (c.0..=c.1).contains(&t)
            }
            Solid::Slab { face, .. } => geom::contains(&plan(face), q),
            Solid::Prism { ring, .. } => geom::contains(ring, q),
            Solid::Mesh { tris, .. } => tris.iter().any(|[a, b, c]| geom::contains(&[P2(a[0], a[1]), P2(b[0], b[1]), P2(c[0], c[1])], q)),
        }
    }

    /// Its corners.
    pub fn corners(&self) -> Vec<P3> {
        let mut out = Vec::new();
        match self {
            Solid::Box { frame, a, c, z, .. } => {
                for (s, t, h) in [a.0, a.1].into_iter().flat_map(|s| [(s, c.0), (s, c.1)]).flat_map(|(s, t)| [(s, t, z.0), (s, t, z.1)]) {
                    let p = frame.o + frame.u * s + frame.n * t;
                    out.push([p.0, p.1, h]);
                }
            }
            Solid::Slab { face, rise, .. } => out.extend(face.iter().flat_map(|p| [*p, [p[0], p[1], p[2] + rise]])),
            Solid::Prism { ring, bottom, top, .. } => {
                out.extend(ring.iter().flat_map(|q| [[q.0, q.1, bottom.at(*q)], [q.0, q.1, top.at(*q)]]))
            }
            Solid::Mesh { tris, .. } => out.extend(tris.iter().flatten()),
        }
        out
    }

    /// The stretches of the line from `p` along unit `u` that lie over it, as distances from `p`.
    pub(crate) fn across(&self, p: P2, u: P2) -> Vec<(f64, f64)> {
        match self {
            Solid::Box { frame, a, c, .. } => {
                // Where the line lies between the box's sides, a pair of them at a time.
                let span = |axis: P2, (lo, hi): (f64, f64)| {
                    let (k0, k1) = ((p - frame.o).dot(axis), u.dot(axis));
                    if k1.abs() < 1e-12 {
                        return (lo..=hi).contains(&k0).then_some((f64::NEG_INFINITY, f64::INFINITY));
                    }
                    let (s0, s1) = ((lo - k0) / k1, (hi - k0) / k1);
                    Some((s0.min(s1), s0.max(s1)))
                };
                match (span(frame.u, *a), span(frame.n, *c)) {
                    (Some(x), Some(y)) if x.0.max(y.0) < x.1.min(y.1) => vec![(x.0.max(y.0), x.1.min(y.1))],
                    _ => Vec::new(),
                }
            }
            Solid::Slab { face, .. } => crossings(&plan(face), p, u),
            Solid::Prism { ring, .. } => crossings(ring, p, u),
            // Not as stretches of the line: one a section cuts, `cuts` slices; one it doesn't is shown beyond it.
            Solid::Mesh { .. } => Vec::new(),
        }
    }

    /// The rings a section along unit `u` from `p`, `len` long, cuts it into, as (along, up) in mm: where it lies over the
    /// line, level or along a sloped face; a convex mesh that `cut` allows is cut by the plane through the line, where its
    /// edges cross it (a tube across is its ring, an ellipse if it is oblique).
    pub fn cuts(&self, p: P2, u: P2, len: f64) -> Vec<Vec<P2>> {
        // A closed mesh, cut where it is: a form that isn't convex (a frame, a chair) as it is, a hole in it a hole.
        if let Solid::Mesh { tris, cut: true, .. } = self
            && let Some(rings) = slice(tris, p, u, len)
        {
            return rings;
        }
        if let Solid::Mesh { tris, cut: true, .. } = self {
            let side = |q: P3| (P2(q[0], q[1]) - p).dot(u.perp());
            let at = |q: P3| P2((P2(q[0], q[1]) - p).dot(u), q[2]);
            let mut pts = Vec::new();
            for [a, b, c] in tris {
                for (x, y) in [(a, b), (b, c), (c, a)] {
                    let (dx, dy) = (side(*x), side(*y));
                    if dx.abs() < 1e-9 {
                        pts.push(at(*x));
                    } else if dx * dy < 0.0 {
                        pts.push(at(*x) + (at(*y) - at(*x)) * (dx / (dx - dy)));
                    }
                }
            }
            let ring = geom::clip(&geom::clip(&geom::hull(pts), |q| q.0), |q| len - q.0);
            return if ring.len() >= 3 && geom::area(&ring) > 1e-6 { vec![ring] } else { Vec::new() };
        }
        self.across(p, u)
            .into_iter()
            .filter_map(|(a, b)| {
                let (a, b) = (a.max(0.0), b.min(len));
                // Level, or along a sloped face.
                let ((a0, a1), (b0, b1)) = (self.z_at(p + u * a), self.z_at(p + u * b));
                (b - a > 1e-6).then(|| vec![P2(a, a0), P2(b, b0), P2(b, b1), P2(a, a1)])
            })
            .collect()
    }

    pub fn tris(&self, out: &mut Vec<Tri>) {
        match self {
            Solid::Box { owner, color, tex, frame, a, c, z } => frame.cuboid(out, *owner, (*color, *tex), *a, *c, *z),
            Solid::Slab { owner, color, tex, face, rise } => prism(out, *owner, (*color, *tex), face, *rise),
            Solid::Prism { owner, color, tex, ring, bottom, top, curve, part, vis } => {
                let (owner, color, tex, part, vis) = (*owner, *color, *tex, *part, *vis);
                // Counter-clockwise, so every face is turned out: a wall's ring runs the other way round.
                let turned: Vec<P2>;
                let ring = if geom::area(ring) < 0.0 {
                    turned = ring.iter().rev().copied().collect();
                    &turned
                } else {
                    ring
                };
                let at = |q: P2, p: &Plane| [q.0, q.1, p.at(q)];
                // A piece of a stair's smooth underside (a negative radius): its underside one surface with its
                // neighbours', and the sides it shares with them (bits of the centre's x) left out.
                let (under, inside) = match curve {
                    Some((c, r)) if *r < 0.0 => (Some((owner, usize::MAX)), c.0.max(0.0) as u32),
                    _ => (None, 0),
                };
                for [a, b, c] in geom::triangulate(ring) {
                    let pt = |i: usize| ring.get(i).copied().unwrap_or_default();
                    out.push(Tri {
                        p: [at(pt(a), top), at(pt(b), top), at(pt(c), top)],
                        owner,
                        color,
                        tex,
                        curve: None,
                        face: None,
                        vis,
                        part,
                    });
                    out.push(Tri {
                        p: [at(pt(a), bottom), at(pt(c), bottom), at(pt(b), bottom)],
                        owner,
                        color,
                        tex,
                        curve: under,
                        face: None,
                        vis,
                        part,
                    });
                }
                let curve = curve.filter(|(_, r)| *r >= 0.0);
                for (i, (a, b)) in geom::ring_edges(ring).enumerate() {
                    if i < 32 && inside & (1 << i) != 0 {
                        continue;
                    }
                    let (a0, b0, a1, b1) = (at(a, bottom), at(b, bottom), at(a, top), at(b, top));
                    // Along a curved wall's face (not across it, where it's cut), which face.
                    let curve = curve
                        .filter(|(c, _)| (b - a).unit().cross((a - *c).unit()).abs() > 0.5)
                        .map(|(c, r)| (owner, usize::from(((a + b) * 0.5).dist(c) > r)));
                    out.push(Tri { p: [a0, b0, b1], owner, color, tex, curve, face: None, vis, part });
                    out.push(Tri { p: [a0, b1, a1], owner, color, tex, curve, face: None, vis, part });
                }
            }
            // Each surface, and each flat face, keyed by its first triangle's place in `out`, which no other form's shares.
            // ponytail: worked out again for each component of an object; keep it per form if many big meshes slow a scene.
            Solid::Mesh { owner, color, tex, tris, caps, round, shared, vis, part, .. } => {
                // A shared surface's key is past any triangle's place, so no other surface's is the same.
                let first = if *shared { usize::MAX - *caps } else { out.len() };
                let (surfaces, faces) = if *round {
                    ((0..tris.len()).map(|i| (i >= *caps).then_some(*caps)).collect(), vec![None; tris.len()])
                } else {
                    facets(tris)
                };
                for ((p, s), f) in tris.iter().zip(surfaces).zip(faces) {
                    out.push(Tri {
                        p: *p,
                        owner: *owner,
                        color: *color,
                        tex: *tex,
                        curve: s.map(|s| (*owner, first + s)),
                        face: f.map(|f| (first + f) as u32),
                        vis: *vis,
                        part: *part,
                    });
                }
            }
        }
    }
}

/// Where the upright plane through the line from `p` along unit `u` cuts closed mesh `tris`, `len` along it, as rings of
/// (along, up) in mm, each counter-clockwise: each loop the plane cuts the mesh's skin in, those inside one taken out of it
/// (a frame cut across its face is a ring round its opening). None where no loop closes, which only an open mesh
/// leaves: the caller then falls back on its hull.
pub(crate) fn slice(tris: &[[P3; 3]], p: P2, u: P2, len: f64) -> Option<Vec<Vec<P2>>> {
    let loops = slice_loops(tris, p, u)?;
    Some(
        regions(&loops)
            .into_iter()
            .map(|piece| geom::clip(&geom::clip(&piece, |q| q.0), |q| len - q.0))
            .filter(|piece| piece.len() >= 3 && geom::area(piece).abs() > 1e-6)
            .collect(),
    )
}

/// The regions a cut's `loops` ([`slice_loops`]) bound, each counter-clockwise: each loop with those just inside it taken
/// out of it, a region with a hole in pieces (a region has no holes). What the cut covers; its outline is the loops.
pub fn regions(loops: &[Vec<P2>]) -> Vec<Vec<P2>> {
    // How many loops hold each: an even count is solid, an odd one a hole in the loop just round it.
    let depth: Vec<usize> = loops
        .iter()
        .enumerate()
        .map(|(i, r)| loops.iter().enumerate().filter(|(j, o)| *j != i && geom::contains(o, r[0])).count())
        .collect();
    let mut out = Vec::new();
    for (i, outer) in loops.iter().enumerate().filter(|(i, _)| depth[*i].is_multiple_of(2)) {
        let holes = loops.iter().enumerate().filter(|(j, h)| depth[*j] == depth[i] + 1 && geom::contains(outer, h[0]));
        let pieces = walls::minus_each(vec![outer.clone()], holes.map(|(_, h)| h));
        out.extend(pieces.into_iter().filter(|piece| piece.len() >= 3 && geom::area(piece).abs() > 1e-6));
    }
    out
}

/// Where the upright plane through the line from `p` along unit `u` cuts closed mesh `tris`, as the loops the plane cuts its
/// skin in, (along, up) in mm, each counter-clockwise, an outline and its holes alike: what a cut is outlined with. [`slice`]
/// makes regions of them, a region with a hole in pieces (it has no holes), whose edges across it are no edges of the cut:
/// a ring's cut drawn from them would show the pieces' seams across it. None where no loop closes.
pub(crate) fn slice_loops(tris: &[[P3; 3]], p: P2, u: P2) -> Option<Vec<Vec<P2>>> {
    // On the plane counts as in front of it, so a corner on it doesn't leave the loop through it twice.
    let side = |q: &P3| (P2(q[0], q[1]) - p).dot(u.perp());
    let at = |q: &P3| P2((P2(q[0], q[1]) - p).dot(u), q[2]);
    // Each point a crossing makes, by its place: a mesh whose edge is split on one side and not the other (as `csg` leaves
    // them) crosses the plane at the same place on both, so places, not edges, join the pieces into loops.
    const NEAR: f64 = 1e-3;
    let cell = |q: P2| ((q.0 / NEAR).floor() as i64, (q.1 / NEAR).floor() as i64);
    let mut points: Vec<P2> = Vec::new();
    let mut grid: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
    let mut point = |q: P2| -> usize {
        let (cx, cy) = cell(q);
        for dx in -1..=1 {
            for dy in -1..=1 {
                if let Some(&i) = grid.get(&(cx + dx, cy + dy)).and_then(|v| v.iter().find(|&&i| points[i].dist(q) < NEAR)) {
                    return i;
                }
            }
        }
        points.push(q);
        grid.entry((cx, cy)).or_default().push(points.len() - 1);
        points.len() - 1
    };
    let mut segments: Vec<(usize, usize)> = Vec::new();
    for tri in tris {
        let s = tri.map(|q| side(&q));
        let crossed: Vec<usize> = (0..3)
            .filter_map(|i| {
                let (a, b, sa, sb) = (tri[i], tri[(i + 1) % 3], s[i], s[(i + 1) % 3]);
                ((sa >= 0.0) != (sb >= 0.0)).then(|| point(at(&a) + (at(&b) - at(&a)) * (sa / (sa - sb))))
            })
            .collect();
        if let [x, y] = crossed.as_slice()
            && x != y
        {
            segments.push((*x, *y));
        }
    }
    if segments.is_empty() {
        return Some(Vec::new());
    }
    // Each loop, walked from a piece not yet taken along those not yet taken; a walk that comes to an end before it comes
    // back is a hole in the skin, and left out.
    let mut by_point: HashMap<usize, Vec<usize>> = HashMap::new();
    for (k, (a, b)) in segments.iter().enumerate() {
        by_point.entry(*a).or_default().push(k);
        by_point.entry(*b).or_default().push(k);
    }
    let mut taken = vec![false; segments.len()];
    let mut loops: Vec<Vec<P2>> = Vec::new();
    let mut open = false;
    for first in 0..segments.len() {
        if taken[first] {
            continue;
        }
        taken[first] = true;
        let (from, mut here) = segments[first];
        let mut ring = vec![points[from]];
        let closed = loop {
            if here == from {
                break true;
            }
            ring.push(points[here]);
            let Some(&k) = by_point.get(&here).and_then(|ks| ks.iter().find(|&&k| !taken[k])) else { break false };
            taken[k] = true;
            let (a, b) = segments[k];
            here = if a == here { b } else { a };
        };
        if !closed {
            open = true;
            continue;
        }
        if ring.len() >= 3 && geom::area(&ring).abs() > 1e-6 {
            loops.push(if geom::area(&ring) < 0.0 { ring.into_iter().rev().collect() } else { ring });
        }
    }
    if open && loops.is_empty() {
        return None;
    }
    Some(loops)
}

/// How far, in degrees, two triangles may turn at the edge they share and still be one surface:
/// the facets a curve is cut into turn less, a crease like a seat's rim more.
pub(crate) const SMOOTH: f64 = 20.0;

/// The curved surfaces and the flat faces a mesh's triangles make: those that share an edge and turn less than
/// [`SMOOTH`] degrees there are one. A surface with a bend in it is a curve, each triangle's as its first triangle's
/// index; one with none is a face, numbered the same way, so two faces in one plane that do not touch are two. None for a
/// triangle with no area, which has no plane to be one.
pub fn facets(tris: &[[P3; 3]]) -> (Vec<Option<usize>>, Vec<Option<usize>>) {
    /// The first triangle of `i`'s surface, as `up` links them, shortening the way as it goes.
    fn first(up: &mut [usize], mut i: usize) -> usize {
        while let Some(&p) = up.get(i)
            && p != i
        {
            let grand = up.get(p).copied().unwrap_or(p);
            if let Some(slot) = up.get_mut(i) {
                *slot = grand;
            }
            i = grand;
        }
        i
    }
    let limit = SMOOTH.to_radians().cos();
    let normals: Vec<P3> = tris.iter().map(|[a, b, c]| unit(cross(sub(*b, *a), sub(*c, *a)))).collect();
    let normal = |i: usize| normals.get(i).copied().unwrap_or_default();
    let mut up: Vec<usize> = (0..tris.len()).collect();
    // The first triangle on each side, whose corners a micron's grid names and [`welded`] joins to a twin in the cells
    // around it.
    // ponytail: a third triangle on a side meets only the first; pair them all if facet lines show.
    let mut edges: HashMap<([i64; 3], [i64; 3]), usize> = HashMap::new();
    let mut canon: HashMap<[i64; 3], [i64; 3]> = HashMap::new();
    let mut bent = Vec::new();
    for (i, t) in tris.iter().enumerate() {
        let mut corner = |k: usize| {
            let p = t.get(k % 3).copied().unwrap_or_default();
            welded(&mut canon, p.map(|x| (x * 1e3).round() as i64), p)
        };
        let corners = [corner(0), corner(1), corner(2)];
        for k in 0..3 {
            let (a, b) = (corners[k], corners[(k + 1) % 3]);
            let j = *edges.entry((a.min(b), a.max(b))).or_insert(i);
            // A triangle with no area has no normal, so it turns 90° from every other.
            let turn = dot(normal(i), normal(j));
            // One plane, whichever way round each triangle is wound, is one face; turning little the same way is one
            // surface. A fold (normals near opposite, so `turn` near -1) is neither.
            let flat = turn.abs() >= 1.0 - 1e-9;
            if j != i && a != b && (turn > limit || flat) {
                let (ri, rj) = (first(&mut up, i), first(&mut up, j));
                if let Some(slot) = up.get_mut(ri.max(rj)) {
                    *slot = ri.min(rj);
                }
                if !flat {
                    bent.push(i);
                }
            }
        }
    }
    let curved: HashSet<usize> = bent.into_iter().map(|i| first(&mut up, i)).collect();
    let mut curves = Vec::with_capacity(tris.len());
    let mut faces = Vec::with_capacity(tris.len());
    for (i, n) in normals.iter().enumerate() {
        let root = first(&mut up, i);
        let (curve, face) = if curved.contains(&root) { (Some(root), None) } else { (None, (dot(*n, *n) > 0.5).then_some(root)) };
        curves.push(curve);
        faces.push(face);
    }
    (curves, faces)
}

/// The corner a rounded `q` stands for: itself, or the first corner already met within the weld, which a cell's edge may
/// have put next door. `p` is `q` before it was rounded: a corner within a micron of another can land either side of a
/// cell's edge, and the two are one point.
fn welded(canon: &mut HashMap<[i64; 3], [i64; 3]>, q: [i64; 3], p: P3) -> [i64; 3] {
    if let Some(c) = canon.get(&q) {
        return *c;
    }
    for dx in -1..=1 {
        for dy in -1..=1 {
            for dz in -1..=1 {
                if dx == 0 && dy == 0 && dz == 0 {
                    continue;
                }
                // Saturated: a corner of 1e300 (or an infinity) rounds to the key's end, where `+` would overflow.
                let next = [q[0].saturating_add(dx), q[1].saturating_add(dy), q[2].saturating_add(dz)];
                if let Some(&c) = canon.get(&next) {
                    // The weld, and the half micron the cell's own rounding may add.
                    let at = c.map(|v| v as f64 * 1e-3);
                    if sub(p, at).iter().all(|v| v.abs() <= 1.5e-3) {
                        canon.insert(q, c);
                        return c;
                    }
                }
            }
        }
    }
    canon.insert(q, q);
    q
}

/// The stretches of the line from `p` along unit `u` that lie over `ring`, as distances from `p`:
/// where it crosses the ring's edges, paired off, in and out.
pub fn crossings(ring: &[P2], p: P2, u: P2) -> Vec<(f64, f64)> {
    // ponytail: a line through a corner it only touches unpairs the rest; nudge it if slabs show gaps.
    let mut cross: Vec<f64> = geom::ring_edges(ring)
        .filter_map(|(a, b)| {
            let (e, den) = (b - a, u.cross(b - a));
            (den.abs() > 1e-12 && (0.0..1.0).contains(&((a - p).cross(u) / den))).then(|| (a - p).cross(e) / den)
        })
        .collect();
    cross.sort_by(f64::total_cmp);
    cross.as_chunks::<2>().0.iter().map(|[s0, s1]| (*s0, *s1)).collect()
}

/// The slabs `face`, and what lies `rise` over it, make: less the shafts through it, each piece of
/// it on the face's plane.
fn slabs(out: &mut Vec<Solid>, m: &Model, owner: Id, color: Rgb, face: Vec<P3>, rise: f64, tex: u32) {
    let (pieces, shafts) = m.less_shafts(&face, rise);
    match (shafts.is_empty(), Plane::of(&face)) {
        (false, Some(plane)) => out.extend(pieces.into_iter().map(|ring| Solid::Slab {
            owner,
            color,
            tex,
            face: ring.iter().map(|q| [q.0, q.1, plane.at(*q)]).collect(),
            rise,
        })),
        _ => out.push(Solid::Slab { owner, color, tex, face, rise }),
    }
}

/// A slab's texture: its type's first layer's material's, where it has one — the material whose surface a plan draws
/// over the slab's top.
fn slab_tex(m: &Model, category: &str, type_name: &str) -> u32 {
    m.type_layers(category, type_name).first().map_or(0, |l| skin(m, &l.material)) & TEXTURE
}

/// The model's solids: walls cut around their openings, door leaves and glass, floor slabs and
/// ceilings, columns, stairs' steps and roofs' slopes.
pub fn solids(m: &Model) -> Vec<Solid> {
    solids_cancellable(m, &|| false).unwrap_or_default()
}

fn solids_cancellable(m: &Model, cancelled: &(dyn Fn() -> bool + Sync)) -> Option<Vec<Solid>> {
    solids_among_cancellable(m, None, 0, cancelled)
}

/// [`solids_cancellable`] of the elements `among` names (none: all), each made against the whole model, so each is what it
/// is in the whole scene.
pub fn solids_among_cancellable(
    m: &Model,
    among: Option<&BTreeSet<Id>>,
    joins: u32,
    cancelled: &(dyn Fn() -> bool + Sync),
) -> Option<Vec<Solid>> {
    let mut out = Vec::new();
    solids_by_batch(m, among, joins, cancelled, |batch| out.extend(batch))?;
    Some(out)
}

/// How many elements' solids [`solids_by_batch`] makes at a time: enough for every render thread, few enough that a big
/// model's solids are never all made at once.
const SOLID_BATCH: usize = 128 * 64;

/// The solids of the elements `among` names (none: every one), in the order [`solids`] makes them, handed to `put` a batch of
/// elements at a time, so what one batch takes is let go before the next is made; none when cancelled.
pub fn solids_by_batch(
    m: &Model,
    among: Option<&BTreeSet<Id>>,
    joins: u32,
    cancelled: &(dyn Fn() -> bool + Sync),
    put: impl FnMut(Vec<Solid>),
) -> Option<()> {
    batches(m, among, joins, cancelled, Parts::default(), put)
}

fn batches(
    m: &Model,
    among: Option<&BTreeSet<Id>>,
    joins: u32,
    cancelled: &(dyn Fn() -> bool + Sync),
    parts: Parts,
    mut put: impl FnMut(Vec<Solid>),
) -> Option<()> {
    if cancelled() {
        return None;
    }
    // What is on each host's faces is found through it: made once, not by every job.
    m.lookup();
    let elements = solid_candidates(m, among);
    let index = walls::Index::new(m).for_layers(joins);
    if cancelled() {
        return None;
    }
    let Some(pool) = (elements.len() >= 1000).then(render_pool).flatten() else {
        put(parts::solids(m, &elements, Some(&index), parts));
        return Some(());
    };
    use rayon::prelude::*;
    for batch in elements.chunks(SOLID_BATCH) {
        // Collect indexed chunks before flattening: triangle order, depth ties and
        // picking are identical to the serial path. Each job owns its object cache.
        let parts = pool.install(|| {
            batch
                .par_chunks(16)
                .with_max_len(1)
                .map(|chunk| (!cancelled()).then(|| parts::solids(m, chunk, Some(&index), parts)))
                .collect::<Vec<_>>()
        });
        put(parts.into_iter().collect::<Option<Vec<_>>>()?.into_iter().flatten().collect());
    }
    Some(())
}

fn solid_candidates<'a>(m: &'a Model, among: Option<&BTreeSet<Id>>) -> Vec<(Id, &'a Element)> {
    match among {
        None => m.elements.iter().map(|(&id, e)| (id, e)).collect(),
        Some(ids) => ids.iter().filter_map(|&id| Some((id, m.elements.get(id)?))).collect(),
    }
}

/// What [`solids_and_extremes`] makes: the solids, each element's farthest points and its box.
pub type Made = (Vec<Solid>, Vec<(Id, Vec<P3>)>, Vec<Option<[P3; 2]>>);

/// Of `points`, those that may be the farthest any way across or up: each place in plan once, and the lowest and highest
/// (of those that aren't NaN, as `f64::min` and `f64::max` leave it out). The farthest of them any way is the farthest of
/// all, to the bit.
pub fn extremes(points: impl Iterator<Item = P3>) -> Vec<P3> {
    let mut seen = std::collections::HashSet::new();
    let (mut low, mut high): (Option<P3>, Option<P3>) = (None, None);
    let mut out = Vec::new();
    for p in points {
        if !p[2].is_nan() {
            if low.is_none_or(|l| p[2] < l[2]) {
                low = Some(p);
            }
            if high.is_none_or(|h| p[2] > h[2]) {
                high = Some(p);
            }
        }
        if seen.insert((p[0].to_bits(), p[1].to_bits())) {
            out.push(p);
        }
    }
    out.extend(low);
    out.extend(high);
    out
}

pub fn witness_geometry(m: &Model, among: &BTreeSet<Id>) -> BTreeMap<Id, crate::dims3d::HostGeometry> {
    if among.is_empty() {
        return BTreeMap::new();
    }
    let (_, placed, boxes) = solids_and_extremes_among(m, Some(among), 0, &|| false).unwrap_or_default();
    let mut result: BTreeMap<_, _> = placed
        .into_iter()
        .zip(boxes)
        .filter_map(|((id, points), bounds)| {
            let bounds = bounds.filter(|b| b.iter().flatten().all(|v| v.is_finite()))?;
            let frame = match m.elements.get(id) {
                Some(Element::Component(c)) => crate::dims3d::ObjectFrame::new(m, c, &points),
                _ => None,
            };
            Some((id, crate::dims3d::HostGeometry { bounds, frame }))
        })
        .collect();
    for &id in among {
        if let std::collections::btree_map::Entry::Vacant(slot) = result.entry(id)
            && let Some(e) = m.elements.get(id)
            && let Some(geom) = crate::dims3d::HostGeometry::without_solid(m, e)
        {
            slot.insert(geom);
        }
    }
    result
}

pub fn solids_and_extremes_among(
    m: &Model,
    among: Option<&BTreeSet<Id>>,
    joins: u32,
    cancelled: &(dyn Fn() -> bool + Sync),
) -> Option<Made> {
    parts_and_extremes(m, among, joins, cancelled, Parts::default())
}

fn parts_and_extremes(
    m: &Model,
    among: Option<&BTreeSet<Id>>,
    joins: u32,
    cancelled: &(dyn Fn() -> bool + Sync),
    parts: Parts,
) -> Option<Made> {
    if cancelled() {
        return None;
    }
    // Without it, each element's levels and hosts are found by going through every element.
    m.lookup();
    let elements = solid_candidates(m, among);
    let index = walls::Index::new(m).for_layers(joins);
    if cancelled() {
        return None;
    }
    let part = |chunk: &[(Id, &Element)]| -> Option<Made> {
        let mut components = crate::component_geometry::Components::new(m);
        let (mut solids, mut placed) = (Vec::new(), Vec::new());
        for &(id, e) in chunk {
            if cancelled() {
                return None;
            }
            match e {
                Element::Component(c) => {
                    let points = if m.solid_target(id) {
                        extremes(lazy_solids(m, id, e, &mut components).iter().flat_map(Solid::corners))
                    } else {
                        components.extremes(c)
                    };
                    placed.push((id, points));
                }
                _ => {
                    let own = make_solids(m, &[(id, e)], Some(&index), &mut components, true, parts);
                    if !own.is_empty() {
                        placed.push((id, extremes(own.iter().flat_map(Solid::corners))));
                    }
                    solids.extend(own);
                }
            }
        }
        let boxes: Vec<Option<[P3; 2]>> = placed.iter().map(|(_, p): &(Id, Vec<P3>)| bounds(p.iter().copied())).collect();
        Some((solids, placed, boxes))
    };
    // A few asked for by name (the hosts of a view's dimensions) may each take long, as a railing cut by its neighbours does:
    // shared out finely. Of a whole model only a big one is.
    let run = match among {
        Some(_) => (elements.len() > 8).then_some(4),
        None => (elements.len() >= 1000).then_some(256),
    };
    let parts = match run.and_then(|n| Some((render_pool()?, n))) {
        Some((pool, n)) => {
            use rayon::prelude::*;
            pool.install(|| elements.par_chunks(n).map(part).collect::<Vec<_>>())
        }
        None => vec![part(&elements)],
    };
    let (mut solids, mut placed, mut boxes) = (Vec::new(), Vec::new(), Vec::new());
    for part in parts {
        if cancelled() {
            return None;
        }
        let (s, p, b) = part?;
        solids.extend(s);
        placed.extend(p);
        boxes.extend(b);
    }
    Some((solids, placed, boxes))
}

/// The solids of an element whose preparation was deferred: a round run reads no wall, and a component no wall index.
pub fn lazy_solids(m: &Model, id: Id, e: &Element, components: &mut crate::component_geometry::Components) -> Vec<Solid> {
    solids_in_with(m, &[(id, e)], None, components)
}

/// Surface quantities share the visible model's face names. Suppress the
/// two sides of a slab tessellation seam before assigning any paint.
pub(crate) fn construction_faces(m: &Model, id: Id, e: &Element) -> Vec<(&'static str, [P3; 3])> {
    construction_faces_in(m, id, e, None)
}

/// [`construction_faces`], the walls round it found through `index`.
pub(crate) fn construction_faces_in(m: &Model, id: Id, e: &Element, index: Option<&walls::Index>) -> Vec<(&'static str, [P3; 3])> {
    let mut tris = Vec::new();
    for solid in solids_in(m, &[(id, e)], index) {
        // The clearance drawn over a stair checks headroom. It has no
        // construction volume or surfaces to paint, even in a view showing it.
        if matches!(e, Element::Stair(_)) && solid.part() as u8 == stairs::PartKind::Headroom.tag() {
            continue;
        }
        solid.tris(&mut tris);
    }
    if matches!(e, Element::Floor(_)) {
        exterior_slab_faces(&mut tris);
    }
    let rules = rules_of(m, std::iter::once(id));
    let rule = rules.get(&id);
    tris.into_iter().filter(|t| t.owner == id).map(|t| (rule.map_or("", |r| r.face(&t.p)), t.p)).collect()
}

/// Wall `id`'s solids: its prisms, round the rectangles of its doors and windows; where the object of one cuts it with voids
/// of its own ([`walls::host_voids_in`]), or a component on one of its faces does ([`Model::hosted_voids`]), each prism they
/// reach as triangles less them, a mesh a section cuts in its own shape. Should cutting fail (too many faces), every opening
/// cuts its rectangle.
/// Element `id`'s imported shape, where it is still the element it was drawn for ([`crate::imported::live`]): each part a mesh in
/// its material's colour, or `color` where it names none.
fn imported_solids(m: &Model, id: Id, color: Rgb) -> Option<Vec<Solid>> {
    let shape = crate::imported::live(m, id)?;
    Some(
        shape
            .parts
            .iter()
            .map(|p| {
                let color = m.materials.get(&p.material).map_or(color, |x| Rgb(x.color[0], x.color[1], x.color[2]));
                Solid::Mesh {
                    owner: id,
                    color,
                    tex: 0,
                    tris: p.tris.to_vec(),
                    caps: 0,
                    round: false,
                    shared: false,
                    cut: true,
                    vis: 0,
                    part: 0,
                }
            })
            .collect(),
    )
}

/// The colour an element's imported shape is drawn in where a part names no material: its kind's.
fn imported_color(e: &Element) -> Rgb {
    match e {
        Element::Floor(_) => SLAB,
        Element::Ceiling(_) => CEILING,
        Element::Roof(_) => ROOF,
        Element::StructuralColumn(_) => STRUCTURE,
        e if e.run().is_some() => STRUCTURE,
        _ => WALL,
    }
}

/// Surface area, enclosed volume and area on an optional horizontal cut.
/// Sum each closed shell separately, keeping all inner faces signed. The
/// projection of the faces below the cut balances its missing horizontal
/// cap, even with multiple openings or disconnected pieces. A partially
/// submerged triangle contributes the corresponding fraction of its area.
pub fn shell_measures(tris: &[[P3; 3]], cut: Option<f64>) -> (f64, f64, f64) {
    let Some(&[origin, ..]) = tris.first() else { return (0., 0., 0.) };
    let (mut surface, mut volume, mut plan) = (0., 0., 0.);
    for &[a, b, c] in tris {
        let n = cross(sub(b, a), sub(c, a));
        surface += dot(n, n).sqrt() / 2.;
        volume += dot(sub(a, origin), n) / 6.;
        if let Some(z) = cut {
            let mut heights = [a[2], b[2], c[2]];
            heights.sort_by(f64::total_cmp);
            let [lo, mid, hi] = heights;
            let fraction = if z < lo {
                0.
            } else if z >= hi {
                1.
            } else if z < mid {
                (z - lo) / (mid - lo) * ((z - lo) / (hi - lo))
            } else {
                1. - (hi - z) / (hi - mid) * ((hi - z) / (hi - lo))
            };
            plan += n[2] * fraction / 2.;
        }
    }
    (surface, volume.abs(), plan.abs())
}

fn wall_solids(m: &Model, id: Id, index: Option<&walls::Index>) -> Vec<Solid> {
    let voids = walls::host_voids_in(m, id, index);
    cut_wall_body(m, id, index, &voids, &walls::beam_seats(m, id, index), walls::Purpose::Framed)
}

pub(crate) fn wall_prism(m: &Model, id: Id, p: walls::Prism) -> Solid {
    let section = m.wall(id).and_then(|w| m.types.wall.get(&w.type_name)).and_then(|t| t.wall_section.as_ref());
    let material = p.section_skin.and_then(|k| section?.skins.get(k)?.material.as_deref());
    let color = material.and_then(|name| m.materials.get(name)).map_or(WALL, |mat| Rgb(mat.color[0], mat.color[1], mat.color[2]));
    Solid::Prism {
        owner: id,
        color,
        tex: material.map_or(0, |name| skin(m, name)),
        ring: p.ring,
        bottom: p.bottom,
        top: p.top,
        curve: p.curve,
        part: 0,
        vis: 0,
    }
}

pub(crate) fn cut_wall_body(
    m: &Model,
    id: Id,
    index: Option<&walls::Index>,
    voids: &[Vec<[P3; 3]>],
    beams: &[Vec<[P3; 3]>],
    purpose: walls::Purpose,
) -> Vec<Solid> {
    let prism = |p| wall_prism(m, id, p);
    // Lofted pieces, cut as a section cuts any mesh.
    let leaning = |voided: bool| -> Vec<Solid> {
        let pieces = if voided { walls::slant::pieces(m, id, true, index) } else { walls::slant::pieces_rect(m, id, index) };
        pieces
            .into_iter()
            .map(|tris| Solid::Mesh {
                owner: id,
                color: WALL,
                tex: 0,
                caps: 0,
                round: false,
                shared: false,
                cut: true,
                tris,
                vis: 0,
                part: 0,
            })
            .collect()
    };
    // Slanted, or joined to a slanted wall at an end: its ends move as it rises.
    let joined = |body: Vec<Solid>| {
        if beams.is_empty() {
            return body;
        }
        let axis = m.wall(id).filter(|w| w.trim_top).map(|w| (w.end - w.start).unit());
        cut_in_frame(id, WALL, body.clone(), beams, axis).unwrap_or(body)
    };
    if walls::slant::lofted(m, id, index) {
        let solids = leaning(true);
        let solids = if voids.is_empty() { solids } else { cut_by_voids(id, WALL, solids, voids).unwrap_or_else(|| leaning(false)) };
        return joined(solids).into_iter().map(|s| shared_faces(m, s)).collect();
    }
    let pieces = |voided| walls::body_prisms(m, id, index, true, voided, purpose).into_iter().map(prism).collect();
    let prisms = pieces(true);
    let body = if voids.is_empty() { prisms } else { cut_by_voids(id, WALL, prisms, voids).unwrap_or_else(|| pieces(false)) };
    let body = joined(body);
    if matches!(purpose, walls::Purpose::Framed) { framed(m, id, body) } else { body }
}

/// A framed wall's solids ([`crate::framing`]): its `body` with its structure layer split off (`FRAMED`, drawn only where a
/// view hides Walls > Framing), and each member a prism in the framing's material (`MEMBER`), all the wall's, so they pick
/// it ([`crate::object::visibility::framing`]). A wall that isn't framed, or can't be, is its body.
fn framed(m: &Model, id: Id, body: Vec<Solid>) -> Vec<Solid> {
    use crate::object::visibility::{FRAMED, MEMBER};
    let Some(w) = m.wall(id).filter(|w| m.wall_framing(w).is_some()) else { return body };
    let (Ok(Some(f)), Some((_, [lo, hi]))) = (crate::framing::wall(m, id), crate::framing::structure(m, w)) else { return body };
    let axis = w.axis();
    let off = |q: P2| axis.project(q).1;
    // Each piece: the side of the band under `lo`, the band, the side over `hi`.
    let sides = |ring: &[P2]| -> [(Vec<P2>, u32); 3] {
        let band = geom::clip(&geom::clip(ring, |q| off(q) - lo), |q| hi - off(q));
        [(geom::clip(ring, |q| lo - off(q)), 0), (band, FRAMED), (geom::clip(ring, |q| off(q) - hi), 0)]
    };
    let mut out = Vec::new();
    let mut meter = crate::csg::Meter::default();
    for s in body {
        match s {
            Solid::Prism { owner, color, tex, ring, bottom, top, curve, part, .. } => {
                for (ring, vis) in sides(&ring) {
                    if ring.len() >= 3 && geom::area(&ring).abs() > 1e-6 {
                        out.push(Solid::Prism { owner, color, tex, ring, bottom, top, curve, part, vis });
                    }
                }
            }
            // Cut by an object's voids: the band's part of it, as a mesh's layers are found ([`layered_with`]).
            Solid::Mesh { owner, color, tex, tris, caps, round, shared, cut, part, .. } => {
                let (lo3, hi3) = tri_box(&tris);
                let s = [lo3, hi3, [lo3[0], hi3[1], 0.0], [hi3[0], lo3[1], 0.0]].map(|p| axis.project(P2(p[0], p[1])).0);
                let (s0, s1) =
                    (s.iter().copied().fold(f64::INFINITY, f64::min) - 1.0, s.iter().copied().fold(f64::NEG_INFINITY, f64::max) + 1.0);
                let ring = vec![axis.at(s0, lo), axis.at(s1, lo), axis.at(s1, hi), axis.at(s0, hi)];
                let mut slab = Vec::new();
                let (bottom, top) = (Plane::flat(lo3[2] - 1.0), Plane::flat(hi3[2] + 1.0));
                Solid::Prism { owner, color, tex, ring, bottom, top, curve: None, part: 0, vis: 0 }.tris(&mut slab);
                let slab: Vec<[P3; 3]> = slab.into_iter().map(|t| t.p).collect();
                let parts = crate::csg::subtract(&tris, &slab, &mut meter).and_then(|outside| {
                    let inside = if outside.is_empty() { tris.clone() } else { crate::csg::subtract(&tris, &outside, &mut meter)? };
                    Ok((inside, outside))
                });
                let Ok((inside, outside)) = parts else {
                    out.push(Solid::Mesh { owner, color, tex, tris, caps, round, shared, cut, vis: 0, part: 0 });
                    continue;
                };
                for (tris, vis) in [(outside, 0), (inside, FRAMED)] {
                    if !tris.is_empty() {
                        out.push(Solid::Mesh { owner, color, tex, tris, caps: 0, round: false, shared, cut, vis, part });
                    }
                }
            }
            other => out.push(other),
        }
    }
    let color = m.materials.get(&f.material).map_or(WALL, |x| Rgb(x.color[0], x.color[1], x.color[2]));
    let tex = skin(m, &f.material);
    // Each ply its own: a doubled stud is two, the joint between them seen.
    out.extend(f.members.iter().flat_map(crate::framing::edit::plies).map(|ply| {
        let p = f.prism(&ply);
        Solid::Prism { owner: id, color, tex, ring: p.ring, bottom: p.bottom, top: p.top, curve: None, part: 0, vis: MEMBER }
    }));
    out
}

/// A framed floor's solids ([`crate::framing::floor`]): its `body` cut at its structure layer's underside and top, that layer's
/// piece marked `FRAMED` (drawn only where a view hides Floors > Framing), and each member a prism in the framing's material
/// (`MEMBER`), all the floor's, so they pick it. A floor that isn't framed, or can't be, is its body.
fn framed_floor(m: &Model, id: Id, body: Vec<Solid>) -> Vec<Solid> {
    use crate::object::visibility::{FLOOR, FRAMED, MEMBER};
    let Some(Element::Floor(fl)) = m.elements.get(id) else { return body };
    let (Some((_, [lo, hi])), Ok(Some(f))) = (crate::framing::floor::framed(m, fl), crate::framing::floor::floor(m, id)) else {
        return body;
    };
    let mut out = Vec::new();
    let mut meter = crate::csg::Meter::default();
    for s in body {
        match s {
            // Level: under the layer, the layer, over it.
            Solid::Slab { owner, color, tex, face, rise } => {
                let ring: Vec<P2> = face.iter().map(|p| P2(p[0], p[1])).collect();
                let bottom = face.first().map_or(lo, |p| p[2]);
                let top = bottom + rise;
                // A wall's layers may have left only some of the slab's depth here.
                for (z0, z1, vis) in [(bottom, lo.min(top), 0), (lo.max(bottom), hi.min(top), FRAMED | FLOOR), (hi.max(bottom), top, 0)] {
                    if z1 - z0 > 1e-6 {
                        let (bottom, top) = (Plane::flat(z0), Plane::flat(z1));
                        out.push(Solid::Prism { owner, color, tex, ring: ring.clone(), bottom, top, curve: None, part: 0, vis });
                    }
                }
            }
            // Cut by the voids of what is on its faces: the layer's part of it, as a framed wall's is found ([`framed`]).
            Solid::Mesh { owner, color, tex, tris, caps, round, shared, cut, part, .. } => {
                let (lo3, hi3) = tri_box(&tris);
                let ring = vec![
                    P2(lo3[0] - 1.0, lo3[1] - 1.0),
                    P2(hi3[0] + 1.0, lo3[1] - 1.0),
                    P2(hi3[0] + 1.0, hi3[1] + 1.0),
                    P2(lo3[0] - 1.0, hi3[1] + 1.0),
                ];
                let mut band = Vec::new();
                Solid::Prism { owner, color, tex, ring, bottom: Plane::flat(lo), top: Plane::flat(hi), curve: None, part: 0, vis: 0 }
                    .tris(&mut band);
                let band: Vec<[P3; 3]> = band.into_iter().map(|t| t.p).collect();
                let parts = crate::csg::subtract(&tris, &band, &mut meter).and_then(|outside| {
                    let inside = if outside.is_empty() { tris.clone() } else { crate::csg::subtract(&tris, &outside, &mut meter)? };
                    Ok((inside, outside))
                });
                let Ok((inside, outside)) = parts else {
                    out.push(Solid::Mesh { owner, color, tex, tris, caps, round, shared, cut, vis: 0, part: 0 });
                    continue;
                };
                for (tris, vis) in [(outside, 0), (inside, FRAMED | FLOOR)] {
                    if !tris.is_empty() {
                        out.push(Solid::Mesh { owner, color, tex, tris, caps: 0, round: false, shared, cut, vis, part });
                    }
                }
            }
            other => out.push(other),
        }
    }
    let color = m.materials.get(&f.material).map_or(SLAB, |x| Rgb(x.color[0], x.color[1], x.color[2]));
    let tex = skin(m, &f.material);
    out.extend(f.members.iter().map(|member| {
        let p = f.prism(member);
        Solid::Prism { owner: id, color, tex, ring: p.ring, bottom: p.bottom, top: p.top, curve: None, part: 0, vis: MEMBER | FLOOR }
    }));
    out
}

/// A framed roof's solids ([`crate::framing::roof`]): each piece of its `body` cut at its structure layer's underside and top,
/// parallel to its slope, that layer's piece marked `FRAMED` (drawn only where a view hides Roofs > Framing), and each member a
/// prism in the framing's material (`MEMBER`), all the roof's, so they pick it. A roof that isn't framed, or can't be, is its
/// body.
fn framed_roof(m: &Model, id: Id, body: Vec<Solid>) -> Vec<Solid> {
    use crate::object::visibility::{FRAMED, MEMBER, ROOF as PIECE};
    let Some(Element::Roof(r)) = m.elements.get(id) else { return body };
    let (Some((_, [f0, f1])), Ok(Some(f))) = (crate::framing::roof::framed(m, r), crate::framing::roof::roof(m, id)) else {
        return body;
    };
    let mut out = Vec::new();
    let mut meter = crate::csg::Meter::default();
    // A piece from `under` up `rise`, plumb: under the layer, the layer, over it.
    let bands = |under: Plane, rise: f64| {
        let at = |share: f64| Plane { z: under.z + rise * share, g: under.g };
        [(at(0.0), at(f0), 0), (at(f0), at(f1), FRAMED | PIECE), (at(f1), at(1.0), 0)]
    };
    for s in body {
        match s {
            Solid::Slab { owner, color, tex, face, rise } => {
                let Some(under) = Plane::of(&face) else {
                    out.push(Solid::Slab { owner, color, tex, face, rise });
                    continue;
                };
                let ring: Vec<P2> = face.iter().map(|p| P2(p[0], p[1])).collect();
                for (bottom, top, vis) in bands(under, rise) {
                    if top.z - bottom.z > 1e-6 {
                        out.push(Solid::Prism { owner, color, tex, ring: ring.clone(), bottom, top, curve: None, part: 0, vis });
                    }
                }
            }
            // Cut by the voids of what is on its faces: the layer's part of it, in the slope its middle lies over, as a framed
            // floor's is found ([`framed_floor`]).
            Solid::Mesh { owner, color, tex, tris, caps, round, shared, cut, part, .. } => {
                let (lo3, hi3) = tri_box(&tris);
                let mid = P2((lo3[0] + hi3[0]) / 2.0, (lo3[1] + hi3[1]) / 2.0);
                let piece = m.roof_prisms(r).into_iter().find(|(ring, ..)| geom::contains(ring, mid));
                let Some((_, under, top)) = piece else {
                    out.push(Solid::Mesh { owner, color, tex, tris, caps, round, shared, cut, vis: 0, part: 0 });
                    continue;
                };
                let [_, (bottom, up, _), _] = bands(under, top.at(mid) - under.at(mid));
                let ring = vec![
                    P2(lo3[0] - 1.0, lo3[1] - 1.0),
                    P2(hi3[0] + 1.0, lo3[1] - 1.0),
                    P2(hi3[0] + 1.0, hi3[1] + 1.0),
                    P2(lo3[0] - 1.0, hi3[1] + 1.0),
                ];
                let mut band = Vec::new();
                Solid::Prism { owner, color, tex, ring, bottom, top: up, curve: None, part: 0, vis: 0 }.tris(&mut band);
                let band: Vec<[P3; 3]> = band.into_iter().map(|t| t.p).collect();
                let parts = crate::csg::subtract(&tris, &band, &mut meter).and_then(|outside| {
                    let inside = if outside.is_empty() { tris.clone() } else { crate::csg::subtract(&tris, &outside, &mut meter)? };
                    Ok((inside, outside))
                });
                let Ok((inside, outside)) = parts else {
                    out.push(Solid::Mesh { owner, color, tex, tris, caps, round, shared, cut, vis: 0, part: 0 });
                    continue;
                };
                for (tris, vis) in [(outside, 0), (inside, FRAMED | PIECE)] {
                    if !tris.is_empty() {
                        out.push(Solid::Mesh { owner, color, tex, tris, caps: 0, round: false, shared, cut, vis, part });
                    }
                }
            }
            other => out.push(other),
        }
    }
    let color = m.materials.get(&f.material).map_or(ROOF, |x| Rgb(x.color[0], x.color[1], x.color[2]));
    let tex = skin(m, &f.material);
    out.extend(f.members.iter().map(|member| {
        let p = f.prism(member);
        Solid::Prism { owner: id, color, tex, ring: p.ring, bottom: p.bottom, top: p.top, curve: None, part: 0, vis: MEMBER | PIECE }
    }));
    out
}

/// A lofted curved wall's piece, its triangles on the wall's faces (cones round its arc, leaning as it leans) put last and
/// `shared`, so its strips' faces are one smooth surface, shaded across and drawn with no edge between them, as an upright
/// curved wall's are, though each strip is a piece of its own. A straight wall's, which are flat and one plane already, and any
/// other solid, as they are.
pub fn shared_faces(m: &Model, solid: Solid) -> Solid {
    let Solid::Mesh { owner, color, tex, tris, caps, round, shared, cut, vis, part } = solid else { return solid };
    let as_it_was = |tris| Solid::Mesh { owner, color, tex, tris, caps, round, shared, cut, vis, part };
    let Some(w) = m.wall(owner) else { return as_it_was(tris) };
    let axis = w.axis();
    if axis.centre().is_none() {
        return as_it_was(tris);
    }
    let base = m.own_base(w);
    let rate = walls::lean(m, w, base + 1.0) - walls::lean(m, w, base);
    let limit = 10f64.to_radians().cos();
    let on_face = |t: &[P3; 3]| {
        let n = unit(cross(sub(t[1], t[0]), sub(t[2], t[0])));
        if dot(n, n) < 0.5 {
            return false;
        }
        let (s, _) = axis.project(P2((t[0][0] + t[1][0] + t[2][0]) / 3.0, (t[0][1] + t[1][1] + t[2][1]) / 3.0));
        // The face there runs along the wall and up it, leaning `rate` across for each mm it rises.
        let (along, across) = (axis.tangent(s), axis.at(s, 1.0) - axis.at(s, 0.0));
        let face = unit(cross([along.0, along.1, 0.0], [across.0 * rate, across.1 * rate, 1.0]));
        dot(n, face).abs() > limit
    };
    let (faces, rest): (Vec<[P3; 3]>, Vec<[P3; 3]>) = tris.into_iter().partition(on_face);
    if faces.is_empty() {
        return as_it_was(rest);
    }
    let caps = rest.len();
    Solid::Mesh { owner, color, tex, tris: rest.into_iter().chain(faces).collect(), caps, round: true, shared: true, cut, vis, part }
}

/// `solids`, element `owner`'s, less `voids`: each solid a void's box reaches as its triangles less them, a mesh in `color`
/// a section cuts in its own shape; the others as they are, so a host nothing reaches is drawn as before. None where cutting
/// fails (too many faces).
fn cut_by_voids(owner: Id, color: Rgb, solids: Vec<Solid>, voids: &[Vec<[P3; 3]>]) -> Option<Vec<Solid>> {
    cut_in_frame(owner, color, solids, voids, None)
}

fn cut_in_frame(owner: Id, color: Rgb, solids: Vec<Solid>, voids: &[Vec<[P3; 3]>], axis: Option<P2>) -> Option<Vec<Solid>> {
    let bounds = |tris: &[[P3; 3]]| {
        let Some(u) = axis else { return tri_box(tris) };
        let mut lo = [f64::INFINITY; 3];
        let mut hi = [f64::NEG_INFINITY; 3];
        for &[x, y, z] in tris.iter().flatten() {
            let q = P2(x, y);
            let p = [q.dot(u), q.dot(u.perp()), z];
            for i in 0..3 {
                lo[i] = lo[i].min(p[i]);
                hi[i] = hi[i].max(p[i]);
            }
        }
        (lo, hi)
    };
    let boxes: Vec<(P3, P3)> = voids.iter().map(|v| bounds(v)).collect();
    let mut meter = crate::csg::Meter::default();
    let mut out = Vec::new();
    for solid in solids {
        let mut made = Vec::new();
        solid.tris(&mut made);
        let mut tris: Vec<[P3; 3]> = made.into_iter().map(|t| t.p).collect();
        let (lo, hi) = bounds(&tris);
        let reached: Vec<usize> = (0..voids.len()).filter(|&k| (0..3).all(|c| boxes[k].0[c] < hi[c] && lo[c] < boxes[k].1[c])).collect();
        if reached.is_empty() {
            out.push(solid);
            continue;
        }
        if let [k] = reached.as_slice() {
            tris = crate::csg::subtract(&tris, &voids[*k], &mut meter).ok()?;
        } else {
            // Keep the same solid between openings. Re-triangulating after
            // every arch multiplies subdivisions and can exhaust the meter,
            // turning even a shallow reveal into a through opening.
            let mut wall = crate::csg::Difference::new(&tris, &mut meter).ok()?;
            for k in reached {
                wall.remove(&voids[k], &mut meter).ok()?;
            }
            tris = wall.finish();
        }
        if !tris.is_empty() {
            out.push(Solid::Mesh { owner, color, tex: 0, caps: 0, round: false, shared: false, cut: true, tris, vis: 0, part: 0 });
        }
    }
    Some(out)
}

/// A floor's, a ceiling's or a roof's solids, as its type and shape make them, before anything placed on its faces cuts it.
pub fn slab_solids(m: &Model, id: Id, e: &Element, index: Option<&walls::Index>) -> Vec<Solid> {
    let mut out = Vec::new();
    match e {
        // Under a variable layer, a shaped floor's underside is level: each piece a prism from it up to its top.
        Element::Floor(f) => {
            let variable = m.floor_under(f).is_some() || !f.upward_cuts.is_empty();
            for (ring, bottom, top) in m.floor_prisms_in(Some(id), f, index) {
                if !variable && bottom.g == top.g {
                    slabs(&mut out, m, id, SLAB, bottom.lift(&ring), top.z - bottom.z, slab_tex(m, "floor", &f.type_name));
                    continue;
                }
                let rise = ring.iter().map(|q| top.at(*q) - bottom.at(*q)).fold(0.0, f64::max);
                for piece in m.less_shafts(&bottom.lift(&ring), rise).0 {
                    out.push(Solid::Prism {
                        owner: id,
                        color: SLAB,
                        tex: slab_tex(m, "floor", &f.type_name),
                        ring: piece,
                        bottom,
                        top,
                        curve: None,
                        part: 0,
                        vis: 0,
                    });
                }
            }
        }
        // The site's ground: its top's pieces, each a slab down to the plane under it.
        Element::Toposolid(t) => {
            for (face, rise) in m.toposolid_slabs(t) {
                slabs(&mut out, m, id, SLAB, face, rise, slab_tex(m, "toposolid", &t.type_name));
            }
        }
        Element::Ceiling(c) => {
            for (face, rise) in m.ceiling_slabs(c) {
                slabs(&mut out, m, id, CEILING, face, rise, slab_tex(m, "ceiling", &c.type_name));
            }
        }
        // Variable layers and independently pitched finishes need distinct upper and lower planes.
        Element::Roof(r) if m.roof_under(r).is_some() || !r.pivot_offsets.is_empty() => {
            for (ring, bottom, top) in m.roof_body(id, r) {
                let rise = ring.iter().map(|q| top.at(*q) - bottom.at(*q)).fold(0.0, f64::max);
                for piece in m.less_shafts(&bottom.lift(&ring), rise).0 {
                    out.push(Solid::Prism {
                        owner: id,
                        color: ROOF,
                        tex: slab_tex(m, "roof", &r.type_name),
                        ring: piece,
                        bottom,
                        top,
                        curve: None,
                        part: 0,
                        vis: 0,
                    });
                }
            }
        }
        Element::Roof(r) => {
            for (face, rise) in m.roof_slabs(r) {
                slabs(&mut out, m, id, ROOF, face, rise, slab_tex(m, "roof", &r.type_name));
            }
        }
        _ => {}
    }
    out
}

/// Floor, ceiling or roof `id`'s solids: [`slab_solids`], less the voids of the components on its faces that reach it
/// ([`Model::hosted_voids`]); should cutting fail, uncut.
/// The solids of floor, roof or toposolid `id` that reach over the box from `lo` to `hi` in plan (a mesh's triangles
/// there only): what a railing on it stands on.
pub(crate) fn top_solids(m: &Model, id: Id, (lo, hi): (P2, P2)) -> Vec<Solid> {
    let Some(e) = m.elements.get(id) else { return Vec::new() };
    let pad = 10.0;
    let near = |q: &[P3]| {
        let (a, b) = q.iter().fold((P2(f64::MAX, f64::MAX), P2(f64::MIN, f64::MIN)), |(a, b), p| {
            (P2(a.0.min(p[0]), a.1.min(p[1])), P2(b.0.max(p[0]), b.1.max(p[1])))
        });
        a.0 <= hi.0 + pad && b.0 >= lo.0 - pad && a.1 <= hi.1 + pad && b.1 >= lo.1 - pad
    };
    let solids = match e {
        Element::Shell(s) => shell_solids(m, id, s),
        Element::Morph(s) => morph_solids(m, id, s),
        _ => host_slab_solids(m, id, e, None),
    };
    solids
        .into_iter()
        .filter_map(|s| match s {
            Solid::Mesh { owner, color, tex, tris, caps: _, round, shared, cut, vis, part } => {
                let tris: Vec<[P3; 3]> = tris.into_iter().filter(|t| near(t)).collect();
                (!tris.is_empty()).then_some(Solid::Mesh { owner, color, tex, tris, caps: 0, round, shared, cut, vis, part })
            }
            other => Some(other),
        })
        .collect()
}

fn shell_solids(m: &Model, id: Id, shell: &crate::shells::Shell) -> Vec<Solid> {
    let solid = |piece: crate::object::Piece| Solid::Mesh {
        owner: id,
        color: m.materials.get(&piece.material).map_or(ROOF, |x| Rgb(x.color[0], x.color[1], x.color[2])),
        tex: skin(m, &piece.material),
        tris: piece.tris,
        caps: piece.caps,
        round: false,
        shared: false,
        cut: true,
        vis: 0,
        part: piece.layer.map_or(0, |k| (k as u32 + 1) << 24),
    };
    shell.solids(m).into_iter().map(solid).collect()
}

/// A morph's solids, each in what its faces show.
fn morph_solids(m: &Model, id: Id, s: &crate::morphs::Morph) -> Vec<Solid> {
    let parts = s.solids(m);
    // Its bodies whole are cut where they are; its skin in parts is cut by `morph_bodies`.
    let whole = parts.iter().all(|p| !p.surface);
    parts.into_iter().map(|p| morph_solid(m, id, p, whole)).collect()
}

fn morph_solid(m: &Model, id: Id, piece: crate::object::Piece, cut: bool) -> Solid {
    let (color, tex) = object_finish(m, id, &piece, COMPONENT);
    let vis = piece.shadow.packed(piece.vis, P2(1., 0.));
    let (caps, tris, round) = (piece.caps, piece.tris, piece.round);
    Solid::Mesh { owner: id, color, tex, caps, tris, round, shared: false, cut, vis, part: 0 }
}

/// The closed bodies a section cuts of morph `id` where what it shows is its skin in parts, which no cut is made of; none of any
/// other element, whose solids are cut as they are.
pub fn morph_bodies(m: &Model, id: Id) -> Vec<Solid> {
    let Some(s) = m.morph(id).filter(|s| s.solids(m).iter().any(|p| p.surface)) else { return Vec::new() };
    s.bodies(m).into_iter().filter(|p| !p.surface).map(|p| morph_solid(m, id, p, true)).collect()
}

fn host_slab_solids(m: &Model, id: Id, e: &Element, index: Option<&walls::Index>) -> Vec<Solid> {
    let solids = slab_solids(m, id, e, index);
    let voids: Vec<Vec<[P3; 3]>> = m.hosted_voids(id).into_iter().flat_map(|(_, v)| v).collect();
    if voids.is_empty() {
        return solids;
    }
    let color = match e {
        Element::Ceiling(_) => CEILING,
        Element::Roof(_) => ROOF,
        _ => SLAB,
    };
    cut_by_voids(id, color, solids.clone(), &voids).unwrap_or(solids)
}

/// Where the level plane at height `z` cuts closed mesh `tris`, as its outlines in plan: each loop, an outline and its holes
/// alike ([`slice_loops`] of the mesh turned on its side, so its upright plane is the level one), what the cut is drawn
/// with; [`level_slice`]'s regions are what it covers.
pub fn level_outlines(tris: &[[P3; 3]], z: f64) -> Vec<Vec<P2>> {
    const FAR: f64 = 1.0e6;
    let turned: Vec<[P3; 3]> = tris.iter().map(|t| t.map(|p| [p[0], p[2] - z, p[1]])).collect();
    let rings = slice_loops(&turned, P2(-FAR, 0.0), P2(1.0, 0.0)).unwrap_or_default();
    rings.into_iter().map(|r| r.into_iter().map(|q| P2(q.0 - FAR, q.1)).collect()).collect()
}

/// Where the level plane at height `z` cuts closed mesh `tris`, as the regions it covers in plan ([`regions`] of its
/// [`level_outlines`]).
pub fn level_slice(tris: &[[P3; 3]], z: f64) -> Vec<Vec<P2>> {
    regions(&level_outlines(tris, z))
}

/// The corners of the box round `tris`.
pub fn tri_box(tris: &[[P3; 3]]) -> (P3, P3) {
    tris.iter().flatten().fold(([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]), |(lo, hi), p| {
        (std::array::from_fn(|k| lo[k].min(p[k])), std::array::from_fn(|k| hi[k].max(p[k])))
    })
}

/// A curtain wall as its panels and mullions, each in its type's material.
fn curtain_solids(out: &mut Vec<Solid>, m: &Model, id: Id, w: &crate::model::Wall, detail: crate::model_options::CurtainParts) {
    use crate::curtain;
    let l = curtain::layout(m, w);
    let looks: Vec<(Rgb, u32)> = l
        .shapes
        .iter()
        .map(|s| {
            let material = curtain_material(m, s);
            let color = m.materials.get(material).map_or(WALL, |x| Rgb(x.color[0], x.color[1], x.color[2]));
            let part = if s.kind == curtain::PartKind::Panel { PANEL } else { MULLION };
            (color, skin(m, material) | part)
        })
        .collect();
    // Its grid's surface: a straight upright wall's line, a curved wall's chords, a slanted wall's slope.
    let f = &l.surface;
    for piece in l.pieces() {
        let Some(p) = l.parts.get(piece.first) else { continue };
        let (Some(s), Some(&(color, tex))) = (l.shapes.get(p.shape as usize), looks.get(p.shape as usize)) else { continue };
        let mode = detail.detail(s.kind);
        if mode == PartDetail::Hidden {
            continue;
        }
        if mode == PartDetail::Axis {
            // The same display wire convention as framing systems. These
            // strokes neither cap a section nor carry the profile material.
            let tris = l.frame_axes(piece).into_iter().flat_map(|[a, b]| rod_triangles(a, b, 1.)).collect();
            parts::sheet(out, id, (color, MULLION), tris, 0);
            continue;
        }
        let [along, up, across] = piece.centre;
        let [da, dz, dc] = piece.size.map(|x| x / 2.0);
        let ax = f.axes(along, p.turn);
        let o3 = f.at(along, up, across);
        // A part in its own axes, `[along, across, up]` from its centre, in the model.
        let world = |c: [f64; 3]| std::array::from_fn(|k| o3[k] + ax[0][k] * c[0] + ax[1][k] * c[1] + ax[2][k] * c[2]);
        if mode == PartDetail::Schematic {
            let grid = |a: f64, z: f64| world([a, -across, z]);
            let pts = [grid(-da, -dz), grid(da, -dz), grid(da, dz), grid(-da, dz)];
            // A single face on the grid plane has no physical depth.
            // Panel edges remain visible without covering the grid.
            let tex = if s.kind == curtain::PartKind::Panel { PANEL | (100 << 24) } else { MULLION };
            parts::quad(out, id, (color, tex), pts, 0);
            continue;
        }
        if s.is_cut() && mode == PartDetail::Full {
            let tris = s.tris().into_iter().map(|t| t.map(world)).collect();
            out.push(Solid::Mesh { owner: id, color, tex, tris, caps: 0, round: false, shared: false, cut: true, vis: 0, part: 0 });
            continue;
        }
        if f.leans() {
            // Tilted with its face: a box can't lean, so its twelve triangles.
            let mut made = Vec::with_capacity(12);
            Frame { o: P2(0.0, 0.0), u: P2(1.0, 0.0), n: P2(0.0, 1.0) }.cuboid(
                &mut made,
                id,
                (color, tex),
                (-da, da),
                (-dc, dc),
                (-dz, dz),
            );
            let tris = made.into_iter().map(|t| t.p.map(world)).collect();
            out.push(Solid::Mesh { owner: id, color, tex, tris, caps: 0, round: false, shared: false, cut: true, vis: 0, part: 0 });
            continue;
        }
        // Round its own centre, which is what makes its triangles a shape placed, to the last bit: see `curtain_copies`.
        let (base, o) = (o3[2] - up, P2(o3[0], o3[1]));
        let (ux, nx) = (P2(ax[0][0], ax[0][1]), P2(ax[1][0], ax[1][1]));
        out.push(Solid::Box {
            owner: id,
            color,
            tex,
            frame: Frame { o, u: ux, n: nx },
            a: (-da, da),
            c: (-dc, dc),
            z: (base + up - dz, base + up + dz),
        });
    }
}

/// The material of a curtain wall's part of this shape; none is empty.
pub fn curtain_material<'a>(m: &'a Model, s: &crate::curtain::Shape) -> &'a str {
    s.material_in(m).unwrap_or("")
}

pub fn solids_in(m: &Model, elements: &[(Id, &Element)], index: Option<&walls::Index>) -> Vec<Solid> {
    solids_in_with(m, elements, index, &mut crate::component_geometry::Components::new(m))
}

/// [`solids_in`], its objects' geometry from `components`.
pub fn solids_in_with(
    m: &Model,
    elements: &[(Id, &Element)],
    index: Option<&walls::Index>,
    components: &mut crate::component_geometry::Components,
) -> Vec<Solid> {
    make_solids(m, elements, index, components, true, Parts::default())
}

/// Original shape before associative operations. Visibility filters are a
/// property of the drawing, not of the operands in this construction.
pub(crate) fn native_solids(m: &Model, id: Id, e: &Element) -> Vec<Solid> {
    make_solids(m, &[(id, e)], None, &mut crate::component_geometry::Components::new(m), false, Parts::default())
}

fn make_solids(
    m: &Model,
    elements: &[(Id, &Element)],
    index: Option<&walls::Index>,
    components: &mut crate::component_geometry::Components,
    finished: bool,
    parts: Parts,
) -> Vec<Solid> {
    let mut out = Vec::new();
    for &(id, e) in elements {
        if finished
            && m.solid_target(id)
            && let Ok(result) = crate::solid_operations::evaluate(m, id)
        {
            out.extend(result);
            continue;
        }
        // Drawn as another program drew it, while it is the element it was drawn for.
        if e.imported().is_some()
            && let Some(solids) = imported_solids(m, id, imported_color(e))
        {
            out.extend(solids);
            continue;
        }
        match e {
            Element::Wall(w) if crate::curtain::pattern(m, w).is_some() => curtain_solids(&mut out, m, id, w, parts.curtain),
            Element::Wall(_) => {
                let body = wall_solids(m, id, index);
                if finished
                    && let Some(index) = index
                    && index.combination == 0
                {
                    crate::solid_cuts::remember_wall(m, id, e, index, &body);
                }
                out.extend(body);
            }
            Element::Floor(_) => out.extend(framed_floor(m, id, host_slab_solids(m, id, e, index))),
            Element::Roof(_) => out.extend(framed_roof(m, id, host_slab_solids(m, id, e, index))),
            Element::Ceiling(_) => out.extend(host_slab_solids(m, id, e, index)),
            Element::Toposolid(_) => out.extend(host_slab_solids(m, id, e, index)),
            Element::Column(_) | Element::StructuralColumn(_) | Element::Footing(_) => {
                let base = if matches!(e, Element::Column(_)) { WALL } else { STRUCTURE };
                let material = m.column_type(e).map_or("", |t| t.material.as_str());
                let color = m.materials.get(material).map_or(base, |x| Rgb(x.color[0], x.color[1], x.color[2]));
                let tex = skin(m, material);
                let from = out.len();
                // Attached, its top follows what's over it, however that slopes: prisms, as a wall's.
                let cut = walls::column_after_contacts(m, id, e, index);
                let uncut = cut.is_none();
                let parts = cut.unwrap_or_else(|| walls::column_prisms(m, e));
                if uncut && parts.is_empty() {
                    let span = m.column_span(e);
                    // A steel section's: its outline up its height, or a tube's pieces round its hole.
                    match e {
                        Element::Column(_) => out.push(slab(id, color, &m.column_outline(e), span)),
                        _ => out.extend(m.column_pieces(e).iter().map(|ring| slab(id, color, ring, span))),
                    }
                }
                for solid in &mut out[from..] {
                    if let Solid::Slab { tex: skin, .. } = solid {
                        *skin = tex;
                    }
                }
                out.extend(parts.into_iter().map(|p| Solid::Prism {
                    owner: id,
                    color,
                    tex,
                    ring: p.ring,
                    bottom: p.bottom,
                    top: p.top,
                    curve: None,
                    part: 0,
                    vis: 0,
                }));
            }
            // A rectangular run is a prism of its outline — mitred where it joins, as the plan fills it — which a
            // section cuts; a round one a tube, its ends cut by the same planes, shown beyond its line; a steel
            // section, its pieces swept along it and cut by those planes too, which a section cuts.
            crate::model::run_arm!(run) => {
                if let (Some(t), Some(g)) = (m.run_type(e), m.run_geom(e)) {
                    let first = out.len();
                    let color = m.materials.get(&t.material).map_or(STRUCTURE, |x| Rgb(x.color[0], x.color[1], x.color[2]));
                    let tex = skin(m, &t.material);
                    // A steel section's pieces end where its outline does: cut by the planes of its joints.
                    let swept = t.profile.as_ref().map_or_else(Vec::new, |p| {
                        let [start, end] = [false, true].map(|at_end| crate::runs::joined_cap(m, id, at_end, &g, index));
                        g.swept(&p.pieces(t.width, t.depth), [start.as_deref(), end.as_deref()])
                    });
                    if g.half_angle != 0.0 {
                        let (tris, caps) = g.arc_mesh();
                        out.push(Solid::Mesh {
                            owner: id,
                            color,
                            tex,
                            tris,
                            caps,
                            round: g.round,
                            shared: false,
                            cut: true,
                            vis: 0,
                            part: 0,
                        });
                    } else if !swept.is_empty() {
                        for piece in swept {
                            out.push(match piece {
                                crate::runs::Swept::Prism(ring, bottom, top) => {
                                    Solid::Prism { owner: id, color, tex, ring, bottom, top, curve: None, part: 0, vis: 0 }
                                }
                                crate::runs::Swept::Mesh(tris, caps) => Solid::Mesh {
                                    owner: id,
                                    color,
                                    tex,
                                    tris,
                                    caps,
                                    round: false,
                                    shared: false,
                                    cut: true,
                                    vis: 0,
                                    part: 0,
                                },
                            });
                        }
                    } else if g.round {
                        let (tris, caps) = g.tube();
                        let cuts: Vec<_> = [false, true]
                            .into_iter()
                            .filter_map(|at_end| crate::runs::end_cuts(m, id, at_end, &g, index))
                            .flatten()
                            .collect();
                        let (tris, caps) = if cuts.is_empty() { (tris, caps) } else { crate::runs::clip_tube(tris, caps, &cuts) };
                        out.push(Solid::Mesh { owner: id, color, tex, tris, caps, round: true, shared: false, cut: true, vis: 0, part: 0 });
                    } else {
                        let prism = |g: &crate::runs::Geom, ring| {
                            let (_, bottom, top) = g.prism();
                            Solid::Prism { owner: id, color, tex, ring, bottom, top, curve: None, part: 0, vis: 0 }
                        };
                        let mesh = |tris: Vec<[P3; 3]>| Solid::Mesh {
                            owner: id,
                            color,
                            tex,
                            caps: tris.len(),
                            tris,
                            round: false,
                            shared: false,
                            cut: true,
                            vis: 0,
                            part: 0,
                        };
                        let mut body = if let Some(joint) = crate::runs::beam::mitre(m, id, &g, index) {
                            mesh(joint.triangles(&g))
                        } else {
                            prism(&g, crate::runs::plan_caps(m, id, &g, index))
                        };
                        let mut meter = crate::csg::Meter::default();
                        for other in crate::runs::beam::cutters(m, id, index) {
                            let cutter = prism(&other, other.footprint());
                            if let Ok(tris) = crate::csg::subtract(&body.triangles(), &cutter.triangles(), &mut meter) {
                                body = mesh(tris);
                            }
                        }
                        out.push(body);
                    }
                    if !run.solid_cuts.is_empty() || !run.contacts.is_empty() {
                        for i in (first..out.len()).rev() {
                            if let Ok(Some(tris)) = crate::solid_cuts::world(m, id, index, run, out[i].triangles()) {
                                if tris.is_empty() {
                                    out.remove(i);
                                } else {
                                    out[i] = Solid::Mesh {
                                        owner: id,
                                        color,
                                        tex,
                                        caps: tris.len(),
                                        tris,
                                        round: false,
                                        shared: false,
                                        cut: true,
                                        vis: 0,
                                        part: 0,
                                    };
                                }
                            }
                        }
                    }
                }
            }
            // A bar: a tube along each straight piece of its path, cut by a section as a round run is.
            // A framing system: its dashed contour in 3D, as a thin wire box round what it owns.
            Element::FramingSystem(sys) => out.extend(system_solids(m, id, sys)),
            Element::Rebar(rb) => {
                let base = m.elevation(rb.level);
                let path: Vec<P3> = rb.path.iter().map(|q| [q[0], q[1], q[2] + base]).collect();
                for (tris, caps) in crate::rebar::tubes(&path, rb.diameter) {
                    out.push(Solid::Mesh {
                        owner: id,
                        color: REBAR,
                        tex: 0,
                        tris,
                        caps,
                        round: true,
                        shared: false,
                        cut: true,
                        vis: 0,
                        part: 0,
                    });
                }
            }
            // A framing member: its box, from the axis and its section's two directions.
            Element::FramingMember(mb) => {
                let color = m.materials.get(&mb.material).map_or(STRUCTURE, |x| Rgb(x.color[0], x.color[1], x.color[2]));
                out.push(Solid::Mesh {
                    owner: id,
                    color,
                    tex: skin(m, &mb.material),
                    tris: box_triangles(&mb.corners()),
                    caps: 0,
                    round: false,
                    shared: false,
                    cut: true,
                    vis: 0,
                    part: 0,
                });
            }
            // Lofted, a skin of triangles from the footprint to the top outline.
            Element::Mass(ms) if ms.lofted() => {
                let tris = crate::massing::tris(&ms.footprint(), &ms.top_ring(), m.span(ms.level, ms.base_offset, ms.top_level, ms.height));
                out.push(Solid::Mesh {
                    owner: id,
                    color: MASS,
                    tex: 0,
                    tris,
                    caps: 0,
                    round: false,
                    shared: false,
                    cut: false,
                    vis: 0,
                    part: 0,
                });
            }
            Element::Mass(ms) => out.push(slab(id, MASS, &ms.footprint(), m.span(ms.level, ms.base_offset, ms.top_level, ms.height))),
            // Each form in its material's colour; a curved one's facets one surface, as a curved wall's are.
            Element::Component(c) => {
                let cut = m.objects.get(&c.object).is_some_and(crate::object::ObjectDefinition::cuts_in_views);
                let x = m.component_placement(c).axes[0];
                for piece in components.solids(c) {
                    let (color, tex) = object_finish(m, id, &piece, COMPONENT);
                    out.push(Solid::Mesh {
                        owner: id,
                        color,
                        tex,
                        tris: piece.tris,
                        caps: piece.caps,
                        round: piece.round,
                        shared: false,
                        cut,
                        vis: piece.shadow.packed(piece.vis, P2(x[0], x[1])),
                        part: 0,
                    });
                }
            }
            // Each layer on its own, in its material's colour.
            Element::Shell(sh) => out.extend(shell_solids(m, id, sh)),
            Element::Morph(s) => out.extend(morph_solids(m, id, s)),
            // Each tread a block from the floor up to it, each landing a slab up to its top; the last
            // riser of a run climbs onto a landing, or the floor above.
            // A stair of a type, built as the type says.
            // Its structure in its material, the finishes over it in theirs.
            Element::Stair(st) if parts.stair.schematic || m.types.stair.contains_key(&st.type_name) => {
                let t = m.types.stair.get(&st.type_name);
                let paint = |name: &str| (m.materials.get(name).map_or(SLAB, |x| Rgb(x.color[0], x.color[1], x.color[2])), skin(m, name));
                let structure = t.map_or(String::new(), |t| t.material.clone());
                let finish =
                    t.map_or(String::new(), |t| if t.cover_material.is_empty() { t.material.clone() } else { t.cover_material.clone() });
                if parts.stair.schematic {
                    parts::stair(&mut out, m, id, st, paint(&finish));
                } else {
                    let finishes = stairs::covers(m, st).into_iter().map(|(r, b, t)| (stairs::PartKind::Finishes, r, b, t)).collect();
                    for (name, solids) in [(structure, stairs::parts_tagged(m, st).unwrap_or_default()), (finish, finishes)] {
                        let solids: Vec<(stairs::PartKind, Vec<P2>, Plane, Plane)> = solids;
                        let (color, tex) = paint(&name);
                        // A triangle under a sloping plane is a piece of a curved flight's underside: the pieces' undersides
                        // are one smooth surface, and the sides two of them share are inside the stair, left out.
                        let piece = |ring: &[P2], bottom: &Plane| ring.len() == 3 && bottom.g.length() > 1e-9;
                        let key = |a: P2, b: P2| {
                            let k = |q: P2| ((q.0 * 100.0).round() as i64, (q.1 * 100.0).round() as i64);
                            if k(a) < k(b) { (k(a), k(b)) } else { (k(b), k(a)) }
                        };
                        type Edge = ((i64, i64), (i64, i64));
                        let mut shared: HashMap<Edge, u32> = HashMap::new();
                        for (_, ring, _, _) in solids.iter().filter(|(_, r, b, _)| piece(r, b)) {
                            for (a, b) in geom::ring_edges(ring) {
                                *shared.entry(key(a, b)).or_default() += 1;
                            }
                        }
                        out.extend(solids.into_iter().map(|(kind, ring, bottom, top)| {
                            let curve = piece(&ring, &bottom).then(|| {
                                let inside = geom::ring_edges(&ring)
                                    .enumerate()
                                    .filter(|(_, (a, b))| shared.get(&key(*a, *b)).is_some_and(|n| *n > 1))
                                    .fold(0u32, |m, (i, _)| m | (1 << i));
                                (P2(f64::from(inside), 0.0), -1.0)
                            });
                            Solid::Prism { owner: id, color, tex, ring, bottom, top, curve, part: u32::from(kind.tag()), vis: 0 }
                        }));
                    }
                }
                // Its headroom, the room clear over its treads and landings: hidden unless a view shows it.
                let headroom = stairs::clearance(m, st);
                out.extend(headroom.into_iter().map(|(ring, bottom, top)| Solid::Prism {
                    owner: id,
                    color: HEADROOM,
                    tex: 60 << 24,
                    ring,
                    bottom,
                    top,
                    curve: None,
                    part: u32::from(stairs::PartKind::Headroom.tag()),
                    vis: 0,
                }));
            }
            Element::Stair(st) => {
                let (base, l) = (m.stair_span(st).0, stairs::stair(m, st));
                for run in &l.runs {
                    // Each riser of this run: a storey of its own height has its own.
                    let each = if run.risers > 0 { (run.z.1 - run.z.0) / f64::from(run.risers) } else { 0.0 };
                    let frame = Frame { o: run.start, u: run.u, n: run.u.perp() };
                    for k in 1..run.risers {
                        let k = f64::from(k);
                        let (a, c) = (((k - 1.0) * run.going(), k * run.going()), (-run.width / 2.0, run.width / 2.0));
                        out.push(Solid::Box { owner: id, color: SLAB, tex: 0, frame, a, c, z: (base, run.z.0 + k * each) });
                    }
                }
                out.extend(l.pads.iter().map(|p| slab(id, SLAB, &p.ring, (base, p.z))));
            }
            // Each run solid from its level up to its slope, each landing up to its top.
            Element::Ramp(r) => {
                let base = m.elevation(r.level);
                let kind = m.types.ramp.get(&r.type_name);
                let colour = |name: &str| m.materials.get(name).map(|x| Rgb(x.color[0], x.color[1], x.color[2]));
                // A type that isn't solid: its layers from the top down under the slope, each of its material's colour.
                let bands: Vec<(f64, Rgb)> = match kind {
                    Some(t) if !t.solid && !t.layers.is_empty() => {
                        t.layers.iter().map(|l| (l.thickness, colour(&l.material).unwrap_or(SLAB))).collect()
                    }
                    Some(t) if !t.solid => vec![(t.thickness, colour(&t.material).unwrap_or(SLAB))],
                    _ => Vec::new(),
                };
                let whole =
                    kind.and_then(|t| colour(&t.material).or_else(|| t.layers.first().and_then(|l| colour(&l.material)))).unwrap_or(SLAB);
                // Its top in tiles, each flat or a plane: a landing whole, a flight a strip of quads between its sides, each
                // flat where it can be, else two triangles.
                let mut tiles: Vec<(Vec<P2>, Plane)> = Vec::new();
                for p in crate::ramps::pieces(m, r) {
                    if p.landing || (p.z.1 - p.z.0).abs() < 1e-9 {
                        tiles.push((p.ring.clone(), Plane::flat(p.z.0)));
                        continue;
                    }
                    let (zl, zr) = (p.heights(&p.left), p.heights(&p.right));
                    for k in 0..p.left.len().saturating_sub(1) {
                        let (Some(&l0), Some(&l1), Some(&r0), Some(&r1)) =
                            (p.left.get(k), p.left.get(k + 1), p.right.get(k), p.right.get(k + 1))
                        else {
                            continue;
                        };
                        let (Some(&a), Some(&b), Some(&c), Some(&d)) = (zl.get(k), zl.get(k + 1), zr.get(k), zr.get(k + 1)) else {
                            continue;
                        };
                        let quad = [(l0, a), (l1, b), (r1, d), (r0, c)];
                        let whole = plane3(quad[0], quad[1], quad[2]).filter(|pl| (pl.at(r0) - c).abs() < 0.5);
                        let parts: Vec<Vec<(P2, f64)>> = match whole {
                            Some(_) => vec![quad.to_vec()],
                            None => vec![vec![quad[0], quad[1], quad[2]], vec![quad[0], quad[2], quad[3]]],
                        };
                        for tri in parts {
                            let (Some(&q0), Some(&q1), Some(&q2)) = (tri.first(), tri.get(1), tri.get(2)) else { continue };
                            let Some(top) = plane3(q0, q1, q2) else { continue };
                            let mut ring: Vec<P2> = tri.iter().map(|q| q.0).collect();
                            ring.dedup_by(|b, a| a.dist(*b) < 1e-6);
                            if ring.len() < 3 || crate::geom::area(&ring).abs() < 1e-3 {
                                continue;
                            }
                            if crate::geom::area(&ring) < 0.0 {
                                ring.reverse();
                            }
                            tiles.push((ring, top));
                        }
                    }
                }
                for (ring, top) in tiles {
                    if bands.is_empty() {
                        out.push(Solid::Prism {
                            owner: id,
                            color: whole,
                            tex: 0,
                            ring,
                            bottom: Plane::flat(base),
                            top,
                            curve: None,
                            part: 0,
                            vis: 0,
                        });
                        continue;
                    }
                    // Each layer as thick square to the slope: deeper, measured straight down, the steeper it is.
                    let k = (1.0 + top.g.dot(top.g)).sqrt();
                    let mut down = 0.0;
                    for (t, color) in &bands {
                        let upper = Plane { z: top.z - down * k, g: top.g };
                        let lower = Plane { z: top.z - (down + t) * k, g: top.g };
                        out.push(Solid::Prism {
                            owner: id,
                            color: *color,
                            tex: 0,
                            ring: ring.clone(),
                            bottom: lower,
                            top: upper,
                            curve: None,
                            part: 0,
                            vis: 0,
                        });
                        down += t;
                    }
                }
            }
            // Each rail, post, baluster and panel in its material's colour; a round one a tube.
            Element::Railing(rl) => {
                if parts.railing.detail == PartDetail::Hidden {
                    continue;
                }
                if parts.railing.detail == PartDetail::Schematic {
                    parts::railing(&mut out, m, id, rl);
                    continue;
                }
                for part in crate::railings::parts(m, rl) {
                    let color = m.materials.get(&part.material).map_or(RAIL, |x| Rgb(x.color[0], x.color[1], x.color[2]));
                    let tex = skin(m, &part.material);
                    // Its category's tag, so a view hides and shows rails, posts, balusters and panels apart.
                    let tag = u32::from(crate::graphics::railing_tag(part.at.kind));
                    if parts.railing.detail == PartDetail::Simplified {
                        let bounds = part.piece.prisms();
                        if !bounds.is_empty() {
                            out.extend(bounds.into_iter().map(|(ring, bottom, top)| Solid::Prism {
                                owner: id,
                                color,
                                tex,
                                ring,
                                bottom,
                                top,
                                curve: None,
                                part: tag,
                                vis: 0,
                            }));
                            continue;
                        }
                    }
                    out.push(match part.piece {
                        crate::railings::Piece::Prism(ring, bottom, top) => {
                            Solid::Prism { owner: id, color, tex, ring, bottom, top, curve: None, part: tag, vis: 0 }
                        }
                        crate::railings::Piece::Tube(g) => {
                            let (tris, caps) = g.tube();
                            Solid::Mesh { owner: id, color, tex, tris, caps, round: true, shared: false, cut: true, vis: 0, part: tag }
                        }
                        crate::railings::Piece::Sweep { path, profile, round, .. } => {
                            let (tris, caps) = crate::railings::sweep(&path, &profile);
                            Solid::Mesh { owner: id, color, tex, tris, caps, round, shared: false, cut: true, vis: 0, part: tag }
                        }
                    });
                }
            }
            // Of an object: each form in its material's colour, cut where a section's line passes through it. Else a door's leaf or a window's glass: a 50 mm panel in the middle of the wall, square to it.
            Element::Door(o) | Element::Window(o) => {
                for (i, piece) in crate::surround::sills(m, e).into_iter().enumerate() {
                    let (color, tex) = object_finish(m, id, &piece, WALL);
                    let crate::object::Piece { tris, caps, .. } = piece;
                    out.push(Solid::Mesh {
                        owner: id,
                        color,
                        tex,
                        tris,
                        caps,
                        round: false,
                        shared: false,
                        cut: true,
                        vis: 0,
                        part: (crate::surround::SILL + i as u32) << 8,
                    });
                }
                let pieces = m.opening_pieces(e);
                if o.object.is_some() || !pieces.is_empty() {
                    let fallback = if matches!(e, Element::Door(_)) { DOOR } else { GLASS };
                    let cut = o.object.as_ref().and_then(|f| m.objects.get(f)).is_none_or(crate::object::ObjectDefinition::cuts_in_views);
                    let x = m.opening_frame(o).map_or(P2(1.0, 0.0), |(_, u, _)| u);
                    for (index, piece) in pieces.into_iter().enumerate() {
                        let (color, tex) = object_finish(m, id, &piece, fallback);
                        // Preserve the part across all faces of each glass
                        // leaf, including its sides and any cuts.
                        let pane = if matches!(e, Element::Door(_) | Element::Window(_)) && tex >> 24 != 0 { index as u32 + 1 } else { 0 };
                        out.push(Solid::Mesh {
                            owner: id,
                            color,
                            tex,
                            tris: piece.tris,
                            caps: piece.caps,
                            round: piece.round,
                            shared: false,
                            cut,
                            vis: piece.shadow.packed(piece.vis, x),
                            part: pane << 8,
                        });
                    }
                } else if let Some(w) = m.wall(o.host)
                    && let Some(h) = walls::hole(m, w, e, o)
                {
                    let color = if matches!(e, Element::Door(_)) { DOOR } else { GLASS };
                    let tex = if matches!(e, Element::Door(_)) { 0 } else { skin(m, m.language.word("Glass")) & !TEXTURE };
                    let axis = w.axis();
                    let u = axis.tangent(o.offset);
                    let at = m.opening_frame(o).map_or_else(|| axis.at(o.offset, walls::centre(m, w)), |f| f.0);
                    let frame = Frame { o: at + u.perp() * o.frame_offset, u, n: u.perp() };
                    let a = (h.s0 - o.offset, h.s1 - o.offset);
                    if o.slanted && w.slant != 0.0 {
                        // Slanted in a slanted wall, it leans with it, staying in the wall all the way up.
                        let frame = Frame { o: axis.at(o.offset, walls::centre(m, w) + o.frame_offset), ..frame };
                        let at = |x: f64, c: f64, z: f64| {
                            let q = frame.o + frame.u * x + frame.n * (c + walls::lean(m, w, z));
                            [q.0, q.1, z]
                        };
                        let ring = |z: f64| vec![at(a.0, -25.0, z), at(a.1, -25.0, z), at(a.1, 25.0, z), at(a.0, 25.0, z)];
                        let tris = walls::slant::closed(ring(h.bottom), ring(h.top));
                        out.push(Solid::Mesh {
                            owner: id,
                            color,
                            tex,
                            tris,
                            caps: 0,
                            round: false,
                            shared: false,
                            cut: true,
                            vis: 0,
                            part: 0,
                        });
                    } else {
                        out.push(Solid::Box { owner: id, color, tex, frame, a, c: (-25.0, 25.0), z: (h.bottom, h.top) });
                    }
                }
            }
            _ => {}
        }
    }
    out
}

/// A slab: `face`, its copy `rise` above, and the sides between them.
fn prism(out: &mut Vec<Tri>, owner: Id, (color, tex): (Rgb, u32), face: &[P3], rise: f64) {
    // Counter-clockwise seen from above, so every face is turned out.
    let turned: Vec<P3>;
    let face = if geom::area(&plan(face)) < 0.0 {
        turned = face.iter().rev().copied().collect();
        &turned
    } else {
        face
    };
    let up = |p: P3| [p[0], p[1], p[2] + rise];
    let pt = |i: usize| face.get(i).copied().unwrap_or_default();
    for [a, b, c] in geom::triangulate(&plan(face)) {
        out.push(Tri { p: [up(pt(a)), up(pt(b)), up(pt(c))], owner, color, tex, curve: None, face: None, vis: 0, part: 0 });
        out.push(Tri { p: [pt(a), pt(c), pt(b)], owner, color, tex, curve: None, face: None, vis: 0, part: 0 });
    }
    for (a, b) in face.iter().zip(face.iter().cycle().skip(1)) {
        out.push(Tri { p: [*a, *b, up(*b)], owner, color, tex, curve: None, face: None, vis: 0, part: 0 });
        out.push(Tri { p: [*a, up(*b), up(*a)], owner, color, tex, curve: None, face: None, vis: 0, part: 0 });
    }
}

/// In model millimetres. Independently placed parts may miss their
/// intended plane by a few microns after a round trip through a CAD file.
pub const FLUSH: f64 = 0.01;

/// A project material overrides the local colour, which may come from the model's pen set.
fn object_finish(m: &Model, id: Id, piece: &crate::object::Piece, fallback: Rgb) -> (Rgb, u32) {
    if let Some(material) = m.materials.get(&piece.material) {
        let [r, g, b] = material.color;
        let mut finish = skin(m, &piece.material);
        if let Some(crate::object::Tint::Color(_, clear)) = piece.tint {
            let opacity = (100 - (finish >> 24)) * (100 - u32::from(clear.min(100)));
            finish = (finish & TEXTURE) | ((100 - (opacity + 50) / 100) << 24);
        }
        return (Rgb(r, g, b), finish);
    }
    match piece.tint {
        Some(crate::object::Tint::Color([r, g, b], clear)) => (Rgb(r, g, b), u32::from(clear) << 24),
        Some(crate::object::Tint::Pen(pen)) => {
            let pen = if pen == 0 { m.element_pen(id).unwrap_or_default() } else { pen };
            let color = m.pen_sets.sets.get(&m.pen_sets.model).and_then(|set| set.entry(pen)).map_or(fallback, |entry| {
                let [r, g, b] = entry.rgb;
                Rgb(r, g, b)
            });
            (color, 0)
        }
        None => (fallback, 0),
    }
}

#[test]
fn part_material_local_rgb_and_model_pen_reach_the_mesh_without_a_texture_index() {
    let m = Model::new("Coatings");
    let def: crate::object::ObjectDefinition = serde_json::from_value(serde_json::json!({
        "types":{"T":{}},
        "forms":[{"profile":[[0,0],[100,0],[100,50],[0,50]],"from":0,"to":40,"tint":{"rgb":[1,0.2,0.6],"transparency":0.65}},
                 {"profile":[[0,0],[100,0],[100,50],[0,50]],"from":40,"to":60,"tint":{"pen":3}}]
    }))
    .unwrap();
    let values = def.values("T", &BTreeMap::new()).unwrap();
    let pieces = def.pieces(&values).unwrap();
    let fallback = Rgb(2, 3, 4);
    assert_eq!(object_finish(&m, 1, &pieces[0], fallback), (Rgb(255, 51, 153), 65 << 24));
    let [r, g, b] = m.pen_sets.sets[&m.pen_sets.model].entry(3).unwrap().rgb;
    assert_eq!(object_finish(&m, 1, &pieces[1], fallback), (Rgb(r, g, b), 0));
}

#[test]
fn part_picture_material_keeps_its_identity_when_opacity_changes() {
    let mut m = Model::new("Coatings");
    let material = m.materials.entry("Ink".into()).or_default();
    material.color = [70, 40, 10];
    material.transparency = 20;
    let def: crate::object::ObjectDefinition = serde_json::from_value(serde_json::json!({
        "types":{"T":{}},
        "forms":[{"profile":[[0,0],[40,0],[40,30],[0,30]],"from":0,"to":4,
                     "material":"Ink","tint":{"rgb":[1,1,1],"transparency":0.5,"material_opacity":true}},
                 {"profile":[[0,0],[40,0],[40,30],[0,30]],"from":4,"to":8,
                     "material":"Ink","tint":{"rgb":[1,1,1],"transparency":0.5}}]
    }))
    .unwrap();
    let values = def.values("T", &BTreeMap::new()).unwrap();
    let pieces = def.pieces(&values).unwrap();
    let key = skin(&m, "Ink") & TEXTURE;
    for (i, clear) in [60_u32, 20].into_iter().enumerate() {
        assert_eq!(object_finish(&m, 1, &pieces[i], Rgb(1, 2, 3)), (Rgb(70, 40, 10), key | clear << 24));
    }
}

/// What a library material gives what is made of it: in the low 22 bits the surface id, one more than where it is in the
/// library's order (0 for none), and in the high 8 how see-through it is, percent.
pub fn skin(m: &Model, name: &str) -> u32 {
    let Some((i, x)) = m.materials.iter().enumerate().find_map(|(i, (k, x))| (k == name).then_some((i, x))) else { return 0 };
    // A flat finish has an identity too. Colour overrides, lighting and
    // equal RGB values must never erase the boundary between two finishes.
    let surface = i as u32 + 1;
    (surface & TEXTURE) | u32::from(x.transparency.min(100)) << 24
}

/// The material a skin ([`skin`]) shows; none for a colour of its own.
pub fn finish_of(m: &Model, tex: u32) -> Option<&str> {
    let at = (tex & TEXTURE).checked_sub(1)?;
    m.materials.keys().nth(at as usize).map(String::as_str)
}

/// A slab with openings is built of closed prisms for measurement and
/// boolean operations. In a scene the two opposite side walls between a
/// pair of those prisms are internal, even in a hidden-line projection.
/// Match the entire quad, since the two faces use opposite diagonals.
pub fn exterior_slab_faces(tris: &mut Vec<Tri>) {
    let point = |p: P3| p.map(|x| (x * 1e3).round() as i64);
    let mut walls = HashMap::new();
    let mut skip = vec![false; tris.len()];
    let mut i = 0;
    while i + 1 < tris.len() {
        let [a, b, q] = tris[i].p;
        let [u, v, p] = tris[i + 1].p;
        if a != u || q != v || b[..2] != q[..2] || a[..2] != p[..2] || q[2] <= b[2] || p[2] <= a[2] {
            i += 1;
            continue;
        }
        let (a, b, p, q) = (point(a), point(b), point(p), point(q));
        if let Some(j) = walls.remove(&(b, a, q, p)) {
            skip[j] = true;
            skip[j + 1] = true;
            skip[i] = true;
            skip[i + 1] = true;
        } else {
            walls.insert((a, b, p, q), i);
        }
        i += 2;
    }
    let mut hidden = skip.into_iter();
    tris.retain(|_| !hidden.next().unwrap_or_default());
}

/// How an element's triangles name their faces.
pub enum Rule {
    /// A wall's: its exterior is to the left of its start to its end.
    Wall(Axis),
    /// A floor's, a roof's or a ceiling's: facing up or down.
    Slab { sides: bool },
    /// Any other: all of it is one face.
    Whole,
}

impl Rule {
    /// The face a triangle is on, or none where it's on no face that can be painted (a wall's top or end).
    pub fn face(&self, p: &[P3; 3]) -> &'static str {
        let n = unit(cross(sub(p[1], p[0]), sub(p[2], p[0])));
        match self {
            Rule::Wall(axis) => {
                let c = P2((p[0][0] + p[1][0] + p[2][0]) / 3.0, (p[0][1] + p[1][1] + p[2][1]) / 3.0);
                crate::hosting::wall_side(n, axis.tangent(axis.project(c).0).perp()).map_or("", |f| f.name())
            }
            Rule::Slab { sides } => crate::hosting::slab_side(n).map_or(if *sides { "sides" } else { "" }, |f| f.name()),
            Rule::Whole => "all",
        }
    }
}

/// The box round `points`, lowest corner and highest; none for no points.
pub fn bounds(points: impl Iterator<Item = P3>) -> Option<[P3; 2]> {
    points.fold(None, |b, p| {
        Some(match b {
            None => [p, p],
            Some([lo, hi]) => [std::array::from_fn(|i| lo[i].min(p[i])), std::array::from_fn(|i| hi[i].max(p[i]))],
        })
    })
}

/// Each paintable element's rule for naming the faces of its triangles, of `owners`.
pub fn rules_of(m: &Model, owners: impl Iterator<Item = Id>) -> HashMap<Id, Rule> {
    let mut rules = HashMap::new();
    for id in owners {
        if rules.contains_key(&id) {
            continue;
        }
        let rule = match m.elements.get(id) {
            Some(Element::Wall(w)) => Some(Rule::Wall(w.axis())),
            Some(e) if matches!(e.category(), "floor" | "roof" | "ceiling") => Some(Rule::Slab { sides: matches!(e, Element::Floor(_)) }),
            Some(e) if paint::faces(e.category()).contains(&"all") => Some(Rule::Whole),
            _ => None,
        };
        if let Some(r) = rule {
            rules.insert(id, r);
        }
    }
    rules
}

/// Each element's top over plan point `p`: the highest top of its solids standing over it.
pub fn tops_at(m: &Model, p: P2) -> BTreeMap<Id, f64> {
    let mut tops = BTreeMap::new();
    for s in solids(m).iter().filter(|s| s.over(p)) {
        let z = s.z_at(p).1;
        let top = tops.entry(s.owner()).or_insert(z);
        *top = f64::max(*top, z);
    }
    tops
}

/// The lens a 3D view is first seen through in perspective, mm.
pub const LENS: f64 = 35.0;

/// A surface the line of sight through a pixel meets: the element it is of, the point it meets it at, and the surface's unit
/// normal, turned toward the camera. What the 3D view orbits about and zooms toward, and what its tools draw on (`workplane`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Surface {
    pub id: Id,
    pub at: P3,
    pub normal: P3,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_face_cut_into_triangles_is_one_face_and_a_square_beside_it_its_own() {
        // Two halves of one square, and a second square only in the same plane, five metres off.
        let a = [[0.0, 0.0, 0.0], [1000.0, 0.0, 0.0], [1000.0, 1000.0, 0.0]];
        let b = [[0.0, 0.0, 0.0], [1000.0, 1000.0, 0.0], [0.0, 1000.0, 0.0]];
        let c = [[5000.0, 0.0, 0.0], [6000.0, 0.0, 0.0], [6000.0, 1000.0, 0.0]];
        let d = [[5000.0, 0.0, 0.0], [6000.0, 1000.0, 0.0], [5000.0, 1000.0, 0.0]];
        let (curves, faces) = facets(&[a, b, c, d]);
        assert!(curves.iter().all(Option::is_none), "no bend, no curved surface");
        assert_eq!(faces[0], faces[1], "the halves of one square are one face");
        assert_eq!(faces[2], faces[3]);
        assert_ne!(faces[0], faces[2], "a square beside it is a face of its own, though one plane: {faces:?}");
    }

    #[test]
    fn a_faces_triangles_stay_one_face_however_they_are_wound_or_rounded() {
        // The two halves of one square: wound the same way, and one of them wound the other way.
        let up = [[0.0, 0.0, 0.0], [1000.0, 0.0, 0.0], [1000.0, 1000.0, 0.0]];
        let over = [[0.0, 0.0, 0.0], [1000.0, 1000.0, 0.0], [0.0, 1000.0, 0.0]];
        let flipped = [[0.0, 0.0, 0.0], [0.0, 1000.0, 0.0], [1000.0, 1000.0, 0.0]];
        for half in [over, flipped] {
            let (curves, faces) = facets(&[up, half]);
            assert!(curves.iter().all(Option::is_none), "no bend, no curved surface");
            assert_eq!(faces[0], faces[1], "{half:?} is the square's other half, not a face of its own");
        }
        // A corner a cell's edge falls between, within the weld: one face.
        let a = [[0.0005, 0.0005, 0.0], [1000.0005, 0.0005, 0.0], [1000.0005, 1000.0005, 0.0]];
        let b = [[0.0004, 0.0004, 0.0], [1000.0004, 0.0004, 0.0], [500.0, 1000.0004, 0.0]];
        let (_, faces) = facets(&[a, b]);
        assert_eq!(faces[0], faces[1], "within a micron the corner is one: {faces:?}");
        // Five times the weld apart: two faces, as the wire pass draws the crack too.
        let c = [[0.005, 0.005, 0.0], [1000.005, 0.005, 0.0], [1000.005, 1000.005, 0.0]];
        let d = [[0.0, 0.0, 0.0], [1000.0, 0.0, 0.0], [500.0, 1000.0, 0.0]];
        let (_, faces) = facets(&[c, d]);
        assert_ne!(faces[0], faces[1], "a crack wider than the weld is two faces: {faces:?}");
    }
}

// Not wired up yet: the sheet export uses it next (#731).
#[cfg(test)]
mod projected_edges;
