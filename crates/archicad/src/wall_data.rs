//! The wall and the openings it hosts must use the same section and levels.
use super::{BTreeMap, Data, HashMap, Id, Level, Records, Result, require, round, wall_outline};
use openarchistudio_core::geom::P2;
use openarchistudio_core::model::{Element, MAX_POINTS, Model, WallTopCut};

/// Variable-length reference lists can precede both the element ID and
/// the reference line. Each link carries a GUID and a local identifier.
pub(super) fn after_links(v: Data<'_>, count_at: usize) -> Result<usize> {
    let count = v.int(count_at)?;
    require(count <= 65536, "wall link count")?;
    let mut at = count_at + 4;
    for _ in 0..count {
        require(v.short(at)? == 6 && v.id(at + 2)? != 0 && v.int(at + 18)? != 0, "wall link")?;
        at += 22;
    }
    Ok(at)
}

pub(super) fn wall_start(v: Data<'_>) -> Result<usize> {
    let after = after_links(v, 116)?;
    if after != 120 {
        require(v.short(114)? == 1 && v.short(after)? == 1, "wall id header")?;
    }
    let len = v.int(after + 2)?;
    require(len <= 65536, "wall id length")?;
    Ok(after + 6 + 2 * len)
}

/// The vertex table follows the closing point and the two contour
/// indices. The following table identifies edges, not corners.
pub(super) fn vertex_keys(v: Data<'_>, at: usize) -> Result<Vec<u32>> {
    let n = v.int(at + 249)?;
    require((4..=100_000).contains(&n), "wall corner count")?;
    let end = at + 277 + 16 * n;
    require(
        v.int(end)? == 0 && v.int(end + 4)? == n && v.short(end + 8)? == 1 && v.int(end + 10)? == n + 1 && v.int(end + 14)? == 0,
        "wall corner directory",
    )?;
    let first = end + 18;
    require(v.int(first)? == v.int(first + 4 * (n - 1))?, "wall corner closure")?;
    let mut keys = Vec::with_capacity(n - 1);
    let mut used = std::collections::HashSet::new();
    for i in 0..n - 1 {
        let key = v.int(first + 4 * i)? as u32;
        require(key != 0 && used.insert(key), "ambiguous wall corner")?;
        keys.push(key);
    }
    Ok(keys)
}

// Static cuts are independent of the roof that made them. The stored
// coordinates start at the original wall base, with y to the left.
fn read_gable(v: Data<'_>, wall: Id) -> Result<Option<WallTopCut>> {
    require(
        v.0.len() == 264
            && v.id(47)? == v.id(0)?
            && v.short(63)? == 3
            && v.short(65)? == 2
            && v.short(67)? == 2
            && v.short(69)? == 1
            && v.short(135)? == 0
            && v.short(137)? == 1
            && v.id(247)? == wall,
        "unknown or unpaired wall crop",
    )?;
    // a*x + b*y + c*z = d. The optional limits are distances projected
    // on (nx, ny), which need not be parallel to either wall axis.
    let (a, b, c, d) = (v.number(71)?, v.number(79)?, v.number(87)?, v.number(95)?);
    let (lo, hi, nx, ny) = (v.number(103)?, v.number(111)?, v.number(119)?, v.number(127)?);
    // An unused cut slot has no plane and no limits. Signed zero occurs
    // in the normal even when the slot retains its original wall link.
    if [a, b, c, d, lo, hi, nx, ny] == [0.; 8] {
        return Ok(None);
    }
    require(c > 1e-9 && (a.hypot(b).hypot(c) - 1.).abs() < 1e-9, "unsupported wall crop normal")?;
    let range = if [lo, hi, nx, ny] == [0.; 4] {
        None
    } else {
        require((nx.hypot(ny) - 1.).abs() < 1e-9 && lo < hi, "unsupported wall crop limits")?;
        Some([nx, ny, 1000. * lo, 1000. * hi])
    };
    Ok(Some(WallTopCut { height: 1000. * d / c, along: -a / c, across: -b / c, range }))
}

// Only cuts constant through the thickness can be represented exactly
// by an editable elevation profile.
#[derive(Clone, Copy)]
struct Gable {
    slope: f64,
    intercept: f64,
    from: f64,
    to: f64,
}

impl Gable {
    fn elevation(cut: WallTopCut, length: f64) -> Option<Self> {
        if cut.across.abs() >= 1e-10 {
            return None;
        }
        let (from, to) = if let Some([nx, ny, lo, hi]) = cut.range {
            if ny.abs() >= 1e-10 {
                return None;
            }
            let (x, y) = (lo / nx, hi / nx);
            (x.min(y), x.max(y))
        } else {
            (0., length)
        };
        Some(Self { slope: if cut.along == 0. { 0. } else { cut.along }, intercept: cut.height, from, to })
    }

    fn height(self, x: f64) -> f64 {
        self.intercept + self.slope * x
    }
}

fn cropped_outline(mut planes: Vec<Gable>, length: f64, height: f64, reversed: bool) -> Result<Vec<P2>> {
    const EPS: f64 = 0.001; // mm
    // The top follows the lowest plane, including the nominal wall top.
    // Increasing distance along the wall can only decrease this slope.
    planes.push(Gable { slope: 0., intercept: height, from: 0., to: length });
    planes.sort_by(|a, b| b.slope.total_cmp(&a.slope).then(a.intercept.total_cmp(&b.intercept)));
    let mut top: Vec<(f64, Gable)> = Vec::new();
    'planes: for plane in planes {
        let start = loop {
            let Some(&(x, previous)) = top.last() else { break 0. };
            if plane.slope == previous.slope {
                continue 'planes;
            }
            let cross = (plane.intercept - previous.intercept) / (previous.slope - plane.slope);
            if cross >= length {
                continue 'planes;
            }
            if cross > x {
                break cross;
            }
            top.pop();
        };
        top.push((start, plane));
    }
    let mut edge = Vec::new();
    for (i, &(x, plane)) in top.iter().enumerate() {
        let end = top.get(i + 1).map_or(length, |p| p.0);
        // Extending bounded cuts to form the envelope is valid only if
        // every contributing segment lies entirely inside its own limits.
        require(plane.from <= x + EPS && end <= plane.to + EPS, "discontinuous or partial wall crop")?;
        edge.push(P2(x, plane.height(x)));
        if i + 1 == top.len() {
            edge.push(P2(length, plane.height(length)));
        }
    }
    require(edge.iter().all(|p| p.1 >= -EPS && p.1 <= height + EPS), "wall crop below base")?;
    if edge.iter().all(|p| p.1 >= height - EPS) {
        return Ok(Vec::new());
    }
    // Rounding the nominal height can create two coincident crest points.
    edge.dedup_by(|a, b| a.dist(*b) < EPS);
    if reversed {
        edge.reverse();
        for p in &mut edge {
            p.0 = length - p.0;
        }
    }
    let mut ring = vec![P2(0., 0.), P2(length, 0.)];
    ring.extend(edge.into_iter().rev().filter(|p| p.1 > EPS));
    require((3..=MAX_POINTS).contains(&ring.len()), "invalid wall crop profile")?;
    Ok(ring)
}

#[test]
fn wall_crop_keeps_the_transverse_slope_and_oblique_limits_but_skips_empty_slots() {
    let owner = 42_u128;
    let mut slot = [0; 264];
    slot[63..71].copy_from_slice(&[3, 0, 2, 0, 2, 0, 1, 0]);
    slot[137] = 1;
    slot[247..263].copy_from_slice(&owner.to_be_bytes());
    let read = |fields: [f64; 8]| {
        let mut bytes = slot;
        for (i, n) in fields.into_iter().enumerate() {
            bytes[71 + i * 8..79 + i * 8].copy_from_slice(&n.to_le_bytes());
        }
        read_gable(Data(&bytes), owner)
    };
    assert!(read_gable(Data(&slot), owner + 1).is_err());
    assert_eq!(read([0., -0., 0., 0., 0., 0., 0., 0.]).unwrap(), None);
    assert!(read([0., 0., 0., 1., 0., 0., 0., 0.]).is_err());
    assert!(read([0., 0., 1., 1., 0., 1., 1., 1.]).is_err());
    let mut plane = read([0.48, -0.36, 0.8, 3.2, 0.3, 1.3, 0.6, 0.8]).unwrap().unwrap();
    assert!(Gable::elevation(plane, 5000.).is_none());
    assert!(Gable::elevation(WallTopCut { across: 0., ..plane }, 5000.).is_none());
    assert!(Gable::elevation(WallTopCut { range: None, ..plane }, 5000.).is_none());
    // The point (1600, 100) on the source wall is (3400, -100) on
    // its reversed native axis. Both fall inside the same strip.
    plane.rebase(5000., true, true);
    assert_eq!(plane.range, Some([-0.6, -0.8, -2700., -1700.]));
    assert!((plane.height + plane.along * 3400. - plane.across * 100. - 3085.).abs() < 1e-8);
}

#[test]
fn wall_crop_limits_keep_the_nominal_top_and_reject_missing_spans() {
    let cut = Gable { slope: -0.5, intercept: 3500., from: 1000., to: 4000. };
    let outline = cropped_outline(vec![cut], 4000., 3000., false).unwrap();
    assert_eq!(outline, [P2(0., 0.), P2(4000., 0.), P2(4000., 1500.), P2(1000., 3000.), P2(0., 3000.)]);
    let partial = Gable { from: 1100., ..cut };
    assert!(cropped_outline(vec![partial], 4000., 3000., false).is_err());
    let below = Gable { slope: -1., ..cut };
    assert!(cropped_outline(vec![below], 4000., 3000., true).is_err());
}

pub(super) fn apply_gables(db: &Records, id: Id, m: &mut Model) -> Result<()> {
    let guid = super::native_guid(id);
    let Some(wall) = m.wall(guid) else { return Ok(()) };
    let v = db.get(id);
    let length = wall.start.dist(wall.end);
    let mut seen = std::collections::HashSet::new();
    let mut planes = Vec::new();
    for i in 0..v.int(116)? {
        let cut = v.id(122 + 22 * i)?;
        if db.is(cut, "wall-gable")
            && seen.insert(cut)
            && let Some(plane) = read_gable(db.get(cut), id)?
        {
            planes.push(plane);
        }
    }
    if planes.is_empty() {
        return Ok(());
    }
    require(
        wall.plan_profile.is_empty()
            && wall.profile.is_empty()
            && wall.top_cuts.is_empty()
            && wall.arc == 0.
            && wall.slant == 0.
            && wall.attach_top.is_none()
            && wall.attach_base.is_none(),
        "wall crop on shaped or attached wall",
    )?;
    let reversed = v.int(wall_start(v)? + 40)? == 1;
    if let Some(elevation) = planes.iter().map(|&cut| Gable::elevation(cut, length)).collect::<Option<Vec<_>>>()
        && let Ok(ring) = cropped_outline(elevation, length, m.top_z(wall) - m.base_z(wall), reversed)
    {
        if !ring.is_empty()
            && let Some(Element::Wall(current)) = m.elements.get_mut(guid)
        {
            current.profile.push(ring);
        }
        return Ok(());
    }
    // A transverse slope or a partial span needs the original plane
    // and both limits. Reversing the wall rotates both local axes.
    if reversed {
        for plane in &mut planes {
            plane.rebase(length, true, true);
        }
    }
    let mut candidate = wall.clone();
    candidate.top_cuts = planes;
    openarchistudio_core::walls::check_top_cuts(m, &candidate).map_err(|why| format!("PLN: {why}"))?;
    if let Some(Element::Wall(current)) = m.elements.get_mut(guid) {
        current.top_cuts = candidate.top_cuts;
    }
    Ok(())
}

fn fields(v: Data<'_>, at: usize, polygon: bool) -> Result<usize> {
    if polygon {
        let n = v.int(at + 249)?;
        require(
            (4..=100_000).contains(&n)
                && v.short(at + 215)? == 31
                && v.int(at + 253)? == 0
                && v.int(at + 257)? == 1
                && v.int(at + 210)? == 127 + 24 * n,
            "unsupported wall contour",
        )?;
        return Ok(at + 14 + v.int(at + 210)?);
    }
    if v.byte(at + 204)? == 1 && v.int(at + 205)? == 2 && v.int(at + 209)? == 0 {
        // A pair of edge records also occurs on straight, rectangular walls.
        // Verify both the coordinates and the section header that follows.
        for i in 0..12 {
            v.number(at + 213 + i * 8)?;
        }
        let next = at + 104;
        require(v.short(next + 205)? == 3 && v.short(next + 209)? == 2 && v.short(next + 213)? == 1, "wall edges")?;
        return Ok(next);
    }
    Ok(at)
}

pub(super) struct Skin {
    pub material: usize,
    pub thickness: f64,
    pub function: &'static str,
}

pub(super) struct Composite {
    pub index: usize,
    pub name: String,
    pub skins: Vec<Skin>,
    thickness: f64,
    hosts: usize,
}

/// The elements a composite is offered to, a bit each (16 is a shell).
const WALL: usize = 4;
pub(super) const SLAB: usize = 8;
pub(super) const ROOF: usize = 32;

impl Composite {
    fn read(v: Data<'_>, at: usize, index: usize) -> Result<Self> {
        let name = v.text(55)?;
        let thickness = v.mm(at + 35)?;
        let count = v.short(at + 43)?;
        require(
            !name.trim().is_empty()
                && v.short(at)? == 1
                && thickness > 0.
                && (1..=openarchistudio_core::model::MAX_LAYERS).contains(&count),
            "composite header",
        )?;
        let mut skins = Vec::with_capacity(count);
        for i in 0..count {
            let pos = at + 45 + i * 23;
            require(v.short(pos)? == 0x105 && v.int(pos + 2)? == 17 && v.short(pos + 6)? == 1, "composite skin header")?;
            let material = v.int(pos + 8)?;
            let thickness = v.mm(pos + 15)?;
            require(material > 0 && thickness > 0., "composite skin")?;
            let function = match v.byte(pos + 14)? {
                1 => "structure",
                5 => "finish",
                6 => "substrate",
                _ => return Err("unsupported composite skin function".into()),
            };
            skins.push(Skin { material, thickness, function });
        }
        let total: f64 = skins.iter().map(|s| s.thickness).sum();
        require((total - thickness).abs() <= 0.001, "composite skin thicknesses")?;
        Ok(Self { index, name, skins, thickness, hosts: v.short(at + 6)? })
    }

    /// The material of the first load-bearing skin, or of the first one.
    pub fn core(&self) -> usize {
        self.skins.iter().find(|s| s.function == "structure").or(self.skins.first()).map_or(0, |s| s.material)
    }
}

#[derive(Default)]
pub(super) struct Composites(HashMap<usize, Option<Composite>>);

impl Composites {
    pub fn read(db: &Records) -> Self {
        let mut result = Self::default();
        for &id in db.ids("composite") {
            let v = db.get(id);
            let Ok(length @ 1..=65536) = v.int(55) else { continue };
            let at = 59 + 2 * length;
            let Ok(index) = v.int(at + 2) else { continue };
            result.0.entry(index).and_modify(|slot| *slot = None).or_insert_with(|| Composite::read(v, at, index).ok());
        }
        result
    }

    fn find(&self, index: usize, host: usize, thickness: f64) -> Option<&Composite> {
        let c = self.0.get(&index)?.as_ref()?;
        (c.hosts & host != 0 && (c.thickness - thickness).abs() <= 0.001).then_some(c)
    }

    /// What a slab or a roof is built of. The building material at `at` is
    /// followed by the kind of structure and the index of its composite; a
    /// composite leaves there the last single material the element had.
    pub fn of(&self, v: Data<'_>, at: usize, host: usize, thickness: f64) -> Result<Option<&Composite>> {
        if v.short(at + 10)? != 2 {
            return Ok(None);
        }
        let found = self.find(v.int(at + 14)?, host, thickness);
        found.map(Some).ok_or_else(|| "composite missing, ambiguous or of another thickness: one material in its place".into())
    }
}

pub(super) struct Section<'a> {
    pub at: usize,
    pub polygon: bool,
    pub reversed: bool,
    pub reference_offset: f64,
    pub thickness: f64,
    pub height: f64,
    pub top: Option<(Id, f64)>,
    pub material: usize,
    pub composite: Option<&'a Composite>,
    pub profile: bool,
    fields: usize,
}

impl<'a> Section<'a> {
    pub fn read(v: Data<'_>, storey: Option<(&BTreeMap<i32, Level>, i32)>, composites: &'a Composites) -> Result<Self> {
        let at = wall_start(v)?;
        let polygon = v.byte(at + 209)? == 1;
        let fields = fields(v, at, polygon)?;
        let [thickness, other] = v.point(at + 77)?;
        let mut height = v.mm(at + 153)?;
        let mut top = None;
        // A zero free height uses offsets from the home and next storeys.
        if height == 0. {
            let (levels, floor) = storey.ok_or("missing wall storeys")?;
            let base = levels.get(&floor).ok_or("missing wall base")?;
            let upper = levels.get(&(floor + 1)).ok_or("missing wall top")?;
            let offset = v.mm(at + 145)?;
            height = round(upper.elevation + offset - base.elevation - v.mm(at + 161)?);
            top = Some((upper.source, offset));
        }
        require(thickness > 0. && height.is_finite() && height > 0., "wall section")?;
        if polygon {
            require(openarchistudio_core::geom::area(&wall_outline(v, at)?).abs() > 0., "degenerate polygonal wall")?;
        } else {
            require(matches!(v.int(at + 40)?, 1 | 3), "wall axis")?;
            require(thickness == other, "wall section")?;
        }
        let structure = v.short(fields + 225)?;
        let (material, composite) = match structure {
            1 | 3 => (v.int(fields + 215)?, None),
            2 => {
                let c = composites
                    .find(v.int(fields + 229)?, WALL, thickness)
                    .ok_or("wall composite missing, ambiguous or of another thickness")?;
                (c.core(), Some(c))
            }
            _ => return Err("unsupported wall structure".into()),
        };
        require(material <= 65535, "wall structure")?;
        let reversed = !polygon && v.int(at + 40)? == 1;
        // The signed shift following the two thicknesses is relative to the
        // outward normal. Reversing the axis already puts that normal on the left.
        // Polygon coordinates are themselves relative to the drawn line.
        let reference_offset = if polygon { 0. } else { v.mm(at + 93)? };
        Ok(Self { at, polygon, reversed, reference_offset, thickness, height, top, material, composite, profile: structure == 3, fields })
    }

    /// The two pens follow the building material and are enabled independently.
    /// A disabled foreground keeps the last index stored in the file.
    pub fn cut_pen(&self, v: Data<'_>) -> Option<u8> {
        let at = self.fields + 219;
        if v.byte(at).ok()? != 1 {
            return None;
        }
        u8::try_from(v.short(at + 1).ok()?).ok().filter(|n| *n != 0)
    }

    pub fn location(&self, v: Data<'_>) -> Result<&'static str> {
        let pos = if v.short(47)? == 131 { self.fields + 239 } else { after_links(v, self.fields + 240)? + 1 };
        Ok(match v.byte(pos)? {
            3 if self.composite.is_some() => "exterior-core",
            4 if self.composite.is_some() => "core-centre",
            5 if self.composite.is_some() => "interior-core",
            // A single structural layer is its own core.
            0 | 3 => "exterior-finish",
            1 | 4 => "centre",
            2 | 5 => "interior-finish",
            _ => return Err("wall reference".into()),
        })
    }
}

#[test]
fn straight_wall_with_edge_records_retains_its_axis_and_material() {
    let at = 126;
    let s = at + 104;
    let mut wall = vec![0; s + 260];
    wall[at + 40] = 3;
    let put = |wall: &mut [u8], offset: usize, n: f64| wall[offset..offset + 8].copy_from_slice(&n.to_le_bytes());
    put(&mut wall, at + 77, 0.065);
    put(&mut wall, at + 85, 0.065);
    put(&mut wall, at + 153, 1.55);
    wall[at + 204] = 1;
    wall[at + 205] = 2;
    put(&mut wall, at + 213, 1.5);
    wall[s + 205] = 3;
    wall[s + 209] = 2;
    wall[s + 213] = 1;
    wall[s + 215] = 17;
    wall[s + 225] = 1;
    let composites = Composites::default();
    let section = Section::read(Data(&wall), None, &composites).unwrap();
    assert!(!section.polygon && !section.reversed && section.top.is_none());
    assert_eq!((section.thickness, section.height, section.material), (65., 1550., 17));
    wall[s + 220] = 37;
    wall[s + 222] = 1;
    wall[s + 223] = 21;
    assert_eq!(section.cut_pen(Data(&wall)), None);
    wall[s + 219] = 1;
    assert_eq!(section.cut_pen(Data(&wall)), Some(37));
    wall[s + 220] = 0;
    assert_eq!(section.cut_pen(Data(&wall)), None);
    wall[s + 221] = 1;
    assert_eq!(section.cut_pen(Data(&wall)), None);
    for (reference, name) in [(3, "exterior-finish"), (4, "centre"), (5, "interior-finish")] {
        wall[s + 245] = reference;
        assert_eq!(section.location(Data(&wall)).unwrap(), name);
    }
    wall[s + 205] = 0;
    assert!(Section::read(Data(&wall), None, &composites).is_err());
}

#[test]
fn wall_links_and_skins_reject_incomplete_records() {
    let mut bytes = vec![0; 158];
    bytes[116] = 2;
    bytes[120] = 6;
    bytes[122] = 4;
    bytes[138] = 1;
    assert!(wall_start(Data(&bytes)).is_err());
    let at = 61;
    let pos = at + 45;
    let mut bytes = vec![0; pos + 23];
    bytes[55] = 1;
    bytes[59] = b'A';
    bytes[at] = 1;
    bytes[at + 6] = 4;
    bytes[at + 35..at + 43].copy_from_slice(&0.18_f64.to_le_bytes());
    bytes[at + 43] = 1;
    bytes[pos..pos + 8].copy_from_slice(&[5, 1, 17, 0, 0, 0, 1, 0]);
    bytes[pos + 8] = 3;
    bytes[pos + 14] = 1;
    bytes[pos + 15..].copy_from_slice(&0.17_f64.to_le_bytes());
    assert!(Composite::read(Data(&bytes), at, 8).is_err());
    bytes[pos + 15..].copy_from_slice(&0.18_f64.to_le_bytes());
    assert!(Composite::read(Data(&bytes), at, 8).is_ok());
    bytes[at + 43] = 2;
    assert!(Composite::read(Data(&bytes), at, 8).is_err());
}
