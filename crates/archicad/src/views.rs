//! AC27 and AC30 public view definitions and references from live paper drawings.
mod dimensions;
mod finishes;
mod index;
mod length_lists;
mod materials;
mod rooms;
mod sections;
mod titles;

use super::*;
use openarchistudio_core::{
    browser::{Folder, Item, SourcePlacement, SourceView},
    geom::P2,
    model::{DimensionSourceOwner, DimensionWitnessSource, Element, PlanView, Viewport},
};

/// Some index drawings include a 0.01 mm clipping allowance around
/// the table. Use the actual upper left corner for the live grid when
/// the source origin or the full column width identifies it exactly.
/// Keep the original frame untouched in the source placement.
fn index_frame(mut frame: [P2; 2], origin: P2, widths: &[f64]) -> [P2; 2] {
    const PAD: f64 = 0.01;
    let close = |v: f64| (v - PAD).abs() < 1e-6;
    let width = frame[1].0 - frame[0].0;
    let step = widths.iter().sum::<f64>() + 2.;
    let n = ((width + 2.) / step).round();
    if width > 2. * PAD && (close(origin.0 - frame[0].0) || (n >= 1. && close((width + 2. - n * step) * 0.5))) {
        frame[0].0 += PAD;
    }
    if frame[1].1 - frame[0].1 > 2. * PAD && close(frame[1].1 - origin.1) {
        frame[1].1 -= PAD;
    }
    frame
}

#[test]
fn sheet_index_frame_recognises_only_measured_clipping_allowances() {
    let a = [P2(10., 20.), P2(112.02, 120.)];
    assert_eq!(index_frame(a, P2(61.01, 70.), &[10., 40.]), [P2(10.01, 20.), a[1]]);
    let b = [P2(-0.01, -50.), P2(88., 0.01)];
    assert_eq!(index_frame(b, P2(0., 0.), &[10., 40.]), [P2(0., -50.), P2(88., 0.)]);
    assert_eq!(index_frame(b, P2(2., 3.), &[10., 40.]), b);
}

/// The saved bounds are in project coordinates. In a vertical drawing
/// station zero is the projection of the start of the section line.
fn window_from_zoom(record: Data<'_>, zero: f64, g: &mut openarchistudio_core::graphics::Graphics) -> Result<()> {
    // Only the untransformed record is established. An unknown orientation
    // must not place the opening window somewhere else in the model.
    let [x, y, a, sx, sy] = [record.real(48)?, record.real(56)?, record.real(64)?, record.real(72)?, record.real(80)?];
    require([x, y, a, sx, sy] == [0., 0., 0., 1., 1.], "unsupported view transform")?;
    match record.byte(47)? {
        1 => {
            let bounds = pair(record, 90)?.map(|p| P2(p.0 - zero, p.1));
            require(bounds.iter().all(|p| p.0.abs() <= openarchistudio_core::model::MAX_COORD), "view station")?;
            g.zoom = Some(bounds);
            g.zoom_fit = false;
        }
        0 => {
            let empty = [record.real(90)?, record.real(98)?, record.real(106)?, record.real(114)?];
            require(empty == [1e35, 1e35, -1e35, -1e35], "unknown view extent")?;
            g.zoom = None;
            g.zoom_fit = true;
        }
        _ => return Err("unknown view window".into()),
    }
    Ok(())
}

#[test]
fn saved_zoom_uses_local_stations_and_distinguishes_empty_from_invalid() {
    let mut bytes = [0u8; 177];
    let write = |bytes: &mut [u8], list: &[f64]| {
        for (i, n) in list.iter().enumerate() {
            bytes[8 * i..8 * i + 8].copy_from_slice(&n.to_le_bytes());
        }
    };
    write(&mut bytes[48..], &[0., 0., 0., 1., 1.]);
    write(&mut bytes[90..], &[10.5, -1., 32., 6.25]);
    bytes[47] = 1;
    let mut g = openarchistudio_core::graphics::Graphics::default();
    window_from_zoom(Data(&bytes), 2500., &mut g).unwrap();
    assert_eq!(g.zoom, Some([P2(8000., -1000.), P2(29500., 6250.)]));
    assert!(!g.zoom_fit);
    bytes[47] = 0;
    assert!(window_from_zoom(Data(&bytes), 0., &mut g).is_err());
    write(&mut bytes[90..], &[1e35, 1e35, -1e35, -1e35]);
    window_from_zoom(Data(&bytes), 0., &mut g).unwrap();
    assert!(g.zoom_fit && g.zoom.is_none());
    bytes[47] = 1;
    assert!(window_from_zoom(Data(&bytes), 0., &mut g).is_err());
    write(&mut bytes[90..], &[1., 2., 3., 5.]);
    write(&mut bytes[64..], &[1.]);
    assert!(window_from_zoom(Data(&bytes), 0., &mut g).is_err());
    assert!(window_from_zoom(Data(&bytes[..43]), 0., &mut g).is_err());
}

/// API_FloorPlanCutDefinition with packed offsets. The first three
/// elevations are relative to the owning, upper and lower storeys.
/// A separate absolute limit only affects elements using that option.
fn floor_cut(v: Data<'_>) -> Result<(Id, openarchistudio_core::model::ViewRange)> {
    use openarchistudio_core::view_range::{Base, Plane, ViewRange};
    let n = v.0.len();
    require(
        matches!(n, 131 | 164)
            && v.short(39)? == 3
            && matches!(v.short(41)?, 130 | 131)
            && v.int(43)? == 3
            && v.short(51)? == 1
            && v.int(91)? == n - 95
            && v.short(95)? == 1
            && v.byte(n - 34)? == 0x12
            && v.id(n - 33)? == 0x31097ec76927444897baf0e6ae72d69b
            && v.byte(n - 1)? == 0,
        "floor plan cut record",
    )?;
    let [cut, top, bottom] = v.point(53)?;
    let (above, below, absolute) = (v.short(77)?, v.short(79)?, v.mm(81)?);
    require(above <= i16::MAX as usize && below <= i16::MAX as usize, "floor plan story count")?;
    let upper = match above {
        0 => Base::Associated,
        1 => Base::Above,
        n => Base::Stories(n as i16),
    };
    let lower = match below {
        0 => Base::Associated,
        1 => Base::Below,
        n => Base::Stories(-(n as i16)),
    };
    let range = ViewRange { cut, absolute_limit: Some(absolute), ..Default::default() }
        .with(Plane::Top, upper, top)
        .with(Plane::Bottom, lower, bottom)
        .with(Plane::Depth, lower, bottom);
    Ok((v.id(n - 17)?, range))
}

fn apply_floor_cut(db: &Records, options: Data<'_>, m: &mut Model, id: Id, report: &mut Compatibility) {
    let ids = db.many(options, "view-plan-cut");
    if ids.is_empty() {
        return;
    }
    let Some(level) = m.plan_level(native_guid(id)) else { return };
    let &[key] = ids.as_slice() else {
        report.partial(id, "ambiguous floor plan cut");
        return;
    };
    let Ok((parent, mut range)) = floor_cut(db.get(key)) else {
        report.partial(id, "unsupported floor plan cut");
        return;
    };
    if !db.is(parent, "view-options") || !std::ptr::eq(db.get(parent).0, options.0) {
        report.partial(id, "mismatched floor plan cut owner");
        return;
    }
    let h = m.range_heights(m.guid(level), &range);
    let partial = h.bottom > h.cut || (range.top.is_some() && h.top < h.cut);
    if partial {
        if range.cut < 0. {
            report.partial(id, "inconsistent floor plan range");
            return;
        }
        range = openarchistudio_core::model::ViewRange { cut: range.cut, absolute_limit: range.absolute_limit, ..Default::default() };
    }
    match m.elements.get_mut(native_guid(id)) {
        Some(Element::Level(l)) => l.view_range = range,
        Some(Element::PlanView(p)) => p.view_range = range,
        _ => return,
    }
    if partial {
        report.partial(id, "floor plan cut retained with partial range limits");
    }
}

#[test]
fn floor_cut_preserves_local_distant_and_absolute_limits() {
    use openarchistudio_core::view_range::{Base, Plane};
    for n in [131, 164] {
        let mut row = vec![0u8; n];
        row[39] = 3;
        row[41] = if n == 131 { 130 } else { 131 };
        row[43] = 3;
        row[51] = 1;
        row[53..61].copy_from_slice(&1.375f64.to_le_bytes());
        row[61..69].copy_from_slice(&0.2f64.to_le_bytes());
        row[69..77].copy_from_slice(&(-0.2f64).to_le_bytes());
        row[77] = 1;
        row[91] = (n - 95) as u8;
        row[95] = 1;
        row[n - 34] = 0x12;
        row[n - 33..n - 17].copy_from_slice(&0x31097ec76927444897baf0e6ae72d69bu128.to_be_bytes());
        row[n - 17..n - 1].copy_from_slice(&91u128.to_be_bytes());
        let (owner, r) = floor_cut(Data(&row)).unwrap();
        assert_eq!((owner, r.cut, r.absolute_limit), (91, 1375., Some(0.)));
        assert_eq!(r.plane(Plane::Top), (Base::Above, 200.));
        assert_eq!(r.plane(Plane::Bottom), (Base::Associated, -200.));
        assert_eq!(r.depth, r.bottom);
        row[53..61].copy_from_slice(&9.5f64.to_le_bytes());
        row[77] = 4;
        row[79] = 3;
        row[81..89].copy_from_slice(&(-2.75f64).to_le_bytes());
        let (_, r) = floor_cut(Data(&row)).unwrap();
        assert_eq!((r.cut, r.absolute_limit), (9500., Some(-2750.)));
        assert_eq!(r.plane(Plane::Top), (Base::Stories(4), 200.));
        assert_eq!(r.plane(Plane::Bottom), (Base::Stories(-3), -200.));
        assert_eq!(r.plane(Plane::Depth), r.plane(Plane::Bottom));
        let mut m = Model::new("Studio");
        let (id, level) = m.levels()[0];
        let cut = level.elevation + r.cut;
        let Some(Element::Level(level)) = m.elements.get_mut(id) else { panic!("missing lower story") };
        level.view_range = r;
        m.check().unwrap();
        let h = m.plan_range(id);
        assert_eq!((h.top, h.cut, h.bottom, h.depth), (f64::INFINITY, cut, f64::NEG_INFINITY, f64::NEG_INFINITY));
        let reopened = Model::from_json(&m.to_json().unwrap()).unwrap();
        assert_eq!(reopened.view_range_of(id), r);
        row[78] = 128;
        assert!(floor_cut(Data(&row)).is_err());
        row[78] = 0;
        row[53..61].copy_from_slice(&f64::NAN.to_le_bytes());
        assert!(floor_cut(Data(&row)).is_err());
        assert!(floor_cut(Data(&row[..100])).is_err());
    }
}

/// The structure option is local to the view. Its 16-bit enum precedes
/// a timestamp and the reverse link to the options that own this row.
fn read_structure(v: Data<'_>) -> Result<(Id, openarchistudio_core::graphics::StructureDisplay)> {
    use openarchistudio_core::graphics::StructureDisplay;
    require(
        v.0.len() == 93
            && v.short(39)? == 1
            && matches!(v.short(41)?, 130 | 131)
            && v.int(43)? == 3
            && v.int(53)? == 36
            && v.short(57)? == 1
            && v.byte(59)? == 0x12
            && v.id(60)? == 0xd7fb8f344d565b4292531ff91da62831
            && v.byte(92)? == 0,
        "structure display record",
    )?;
    // API_StructureDisplay values, not the order of the labels in the menu.
    let mode = match v.short(47)? {
        0 => StructureDisplay::EntireModel,
        1 => StructureDisplay::CoreOnly,
        2 => StructureDisplay::WithoutFinishes,
        3 => StructureDisplay::LoadBearingCoreOnly,
        _ => return Err("unknown structure display".into()),
    };
    Ok((v.id(76)?, mode))
}

pub(super) fn structure_option(db: &Records, options: Data<'_>) -> Result<Option<openarchistudio_core::graphics::StructureDisplay>> {
    let ids = db.many(options, "view-structure");
    if ids.is_empty() {
        return Ok(None);
    }
    let &[id] = ids.as_slice() else { return Err("ambiguous structure display".into()) };
    let (parent, mode) = read_structure(db.get(id))?;
    require(db.is(parent, "view-options") && std::ptr::eq(db.get(parent).0, options.0), "mismatched structure display owner")?;
    Ok(Some(mode))
}

#[test]
fn structure_display_recognises_versioned_values_and_rejects_bad_headers() {
    use openarchistudio_core::graphics::StructureDisplay::*;
    let mut row = [0u8; 93];
    row[39] = 1;
    row[43] = 3;
    row[53] = 36;
    row[57] = 1;
    row[59] = 0x12;
    row[60..76].copy_from_slice(&0xd7fb8f344d565b4292531ff91da62831u128.to_be_bytes());
    row[76..92].copy_from_slice(&67u128.to_be_bytes());
    for version in [130, 131] {
        row[41] = version;
        for (i, mode) in [EntireModel, CoreOnly, WithoutFinishes, LoadBearingCoreOnly].into_iter().enumerate() {
            row[47] = i as u8;
            assert_eq!(read_structure(Data(&row)).unwrap(), (67, mode));
        }
    }
    for (offset, invalid) in [(47, 4), (48, 1), (39, 0), (41, 132), (60, 0), (59, 0), (57, 2)] {
        let mut bad = row;
        bad[offset] = invalid;
        assert!(read_structure(Data(&bad)).is_err());
    }
    assert!(read_structure(Data(&row[..92])).is_err());
}

fn saved_projection<'a>(db: &'a Records, id: Id) -> Result<Data<'a>> {
    let options = navigator::options(db, id)?;
    db.one(options, "view-projection")
}

/// The projection stores two consecutive, length-prefixed UTF-16 names
/// just before its fixed trailer. Only the first names the 3D style.
/// The preceding renderer data is variable even within a file version.
pub(super) fn projection_edges(db: &Records, settings: Data<'_>) -> Option<bool> {
    if !matches!((settings.short(39).ok()?, settings.short(41).ok()?, settings.short(43).ok()?), (8, 130, 3) | (9, 131, 3)) {
        return None;
    }
    let end = settings.0.len().checked_sub(78)?;
    let mut names = (end.saturating_sub(4096).max(91)..end.saturating_sub(10)).filter_map(|i| {
        if settings.short(i - 2).ok()? != 1 {
            return None;
        }
        let n = settings.int(i).ok()?;
        if n == 0 || n > (end - i - 10) / 2 {
            return None;
        }
        let second = i + 6 + n * 2;
        if settings.short(second - 2).ok()? != 1 || settings.int(second).ok()?.checked_mul(2)? != end - second - 4 {
            return None;
        }
        settings.text(second).ok()?;
        settings.text(i).ok()
    });
    let name = names.next()?;
    if names.next().is_some() {
        return None;
    }
    let mut matches = db.ids("projection-style").iter().map(|&id| db.get(id)).filter(|style| style.text(51).is_ok_and(|s| s == name));
    let style = matches.next()?;
    if matches.next().is_some() || !matches!((style.short(39).ok()?, style.short(41).ok()?, style.short(43).ok()?), (1, 130 | 131, 3)) {
        return None;
    }
    match style.byte(55 + 2 * name.encode_utf16().count() + 33).ok()? {
        0 => Some(false),
        1 => Some(true),
        _ => None,
    }
}

fn projection_axes(settings: Data<'_>, origin: usize) -> Result<[[f64; 3]; 2]> {
    let mut r = [0.; 3];
    let mut u = [0.; 3];
    for i in 0..3 {
        let factor = settings.number(origin + 16 * i)?;
        let angle = settings.number(origin + 16 * i + 8)?.to_radians();
        r[i] = factor * angle.cos();
        u[i] = -factor * angle.sin();
    }
    Ok([r, u])
}

#[derive(Debug, PartialEq)]
enum DocumentSelection {
    All,
    Explicit { start: usize, count: usize },
    Projected,
}

// The element selection and the 3D filter have different headers. Keep
// the explicit list intact, including references to missing elements.
fn document_layout(v: Data<'_>) -> Result<(usize, usize, DocumentSelection)> {
    // The compact filter precedes the same element list. A second
    // projection block adds 84 bytes *after* the selected GUIDs.
    let compact = v.short(42)? == 5 && v.short(44)? == 3 && v.short(46)? == 2 && v.short(48)? == 0x701 && v.int(50)? == 34;
    let start = if compact { 196 } else { 514 };
    let count = v.int(start - 4)?;
    let end = count.checked_mul(16).and_then(|n| n.checked_add(start));
    let tail = end.and_then(|i| v.0.len().checked_sub(i));
    let (origin, selection) = if let (Some(end), Some(size @ (517 | 521 | 601 | 605))) = (end, tail) {
        let selection = if v.byte(start - 6)? == 1 { DocumentSelection::Explicit { start, count } } else { DocumentSelection::All };
        let origin = if size >= 601 {
            require(
                v.int(end + 6)? == 10 && v.short(end + 10)? == 2 && v.int(end + 12)? == 2 && v.int(end + 16)? == 24,
                "unknown document projection blocks",
            )?;
            require(v.short(end + 185)? == 3 && v.short(end + 187)? == 1, "unknown document camera")?;
            end + 296
        } else {
            end + 212
        };
        (origin, selection)
    } else {
        // The first GUID array lists element classes. The filter also
        // stores a marquee polygon and an independent list of references.
        // Neither array tells us which elements the document actually drew.
        let classes = v.int(66)?;
        require(v.short(42)? == 5 && v.short(44)? == 3 && v.short(64)? == 1 && (1..=1024).contains(&classes), "unknown document filter")?;
        let at = 70 + 16 * classes;
        require(v.short(at)? == 2 && v.short(at + 2)? == 1 && v.int(at + 4)? == 0 && v.short(at + 8)? == 1, "unknown document marquee")?;
        let points = v.int(at + 10)?;
        require((3..=65536).contains(&points), "document marquee size")?;
        let refs = at + 14 + 16 * points + 88;
        let n = v.int(refs + 2)?;
        require(v.short(refs)? == 1 && n <= v.0.len() / 16, "document filter extent")?;
        let origin = refs + 6 + 16 * n + 128;
        require(v.short(origin - 111)? == 3 && v.short(origin - 109)? == 1, "unknown document camera")?;
        (origin, DocumentSelection::Projected)
    };
    // Both additional words in version 4 follow the projection axes.
    let extra = match v.short(origin + 134)? {
        3 => 0,
        4 => 4,
        _ => return Err("unsupported projection options".into()),
    };
    require(v.0.len() == origin + 305 + extra, "unknown projection layout")?;
    Ok((origin, extra, selection))
}

#[test]
fn document_filter_keeps_the_projection_after_the_marquee_separate_from_explicit_selection() {
    let mut list = vec![0; 726 + 16 + 309];
    list[508] = 1;
    list[510] = 1;
    list[742 + 134] = 4;
    assert_eq!(document_layout(Data(&list)).unwrap(), (742, 4, DocumentSelection::Explicit { start: 514, count: 1 }));
    list[508] = 0;
    assert_eq!(document_layout(Data(&list)).unwrap().2, DocumentSelection::All);

    let mut filter = vec![0; 70 + 3 * 16];
    filter[42] = 5;
    filter[44] = 3;
    filter[64] = 1;
    filter[66] = 3;
    filter.extend([2, 0, 1, 0, 0, 0, 0, 0, 1, 0, 5, 0, 0, 0]);
    filter.extend([0; 5 * 16 + 88]);
    let refs = filter.len();
    filter.extend([1, 0, 3, 0, 0, 0]);
    filter.extend([0; 3 * 16 + 128]);
    let origin = filter.len();
    filter[origin - 111] = 3;
    filter[origin - 109] = 1;
    filter.extend([0; 305]);
    filter[origin + 134] = 3;
    assert_eq!(document_layout(Data(&filter)).unwrap(), (origin, 0, DocumentSelection::Projected));
    filter[refs + 2] += 1;
    assert!(document_layout(Data(&filter)).is_err());
}

#[test]
fn extended_projection_follows_the_selected_elements_in_both_filter_layouts() {
    for start in [196, 514] {
        let end = start + 32;
        let mut b = vec![0; end + 601];
        if start == 196 {
            b[42..54].copy_from_slice(&[5, 0, 3, 0, 2, 0, 1, 7, 34, 0, 0, 0]);
        }
        b[start - 6] = 1;
        b[start - 4] = 2;
        b[end + 6] = 10;
        b[end + 10] = 2;
        b[end + 12] = 2;
        b[end + 16] = 24;
        b[end + 185] = 3;
        b[end + 187] = 1;
        b[end + 296 + 134] = 3;
        assert_eq!(document_layout(Data(&b)).unwrap(), (end + 296, 0, DocumentSelection::Explicit { start, count: 2 }));
        b[end + 12] = 1;
        assert!(document_layout(Data(&b)).is_err());
    }
}

// A projection stores both a camera and parallel axes. Only its mode says
// which to use. The camera's cone spans the horizontal width of the image.
fn saved_camera(settings: Data<'_>) -> Result<openarchistudio_core::model::View3D> {
    use openarchistudio_core::model::{Perspective, TOL, View3D, ViewCamera};
    use openarchistudio_core::view3d::{FILM, MAX_LENS, MIN_LENS, sub};
    require(
        matches!((settings.short(39)?, settings.short(41)?, settings.short(43)?), (8, 130, 3) | (9, 131, 3)),
        "unknown perspective layout",
    )?;
    require(settings.byte(90)? == 1, "expected a perspective projection")?;
    let eye = settings.point(91)?;
    let target = settings.point(115)?;
    let cone = settings.number(139)?;
    let roll = settings.number(147)?;
    require(settings.byte(155)? == 0, "two-point perspective is unsupported")?;
    require(roll.abs() < 1e-8, "camera roll is unsupported")?;
    require(cone > 0. && cone < 180., "invalid camera view cone")?;
    let lens = FILM * 0.5 / (cone.to_radians() * 0.5).tan();
    require((MIN_LENS..=MAX_LENS).contains(&lens), "camera view cone exceeds the native lens range")?;
    let [x, y, z] = sub(eye, target);
    let horizontal = x.hypot(y);
    require(horizontal.hypot(z) > TOL, "coincident camera eye and target")?;
    let elevation = z.atan2(horizontal).to_degrees();
    require(elevation.abs() <= 89., "camera direction exceeds the native elevation range")?;
    Ok(View3D {
        azimuth: y.atan2(x).to_degrees(),
        elevation,
        camera: Some(ViewCamera { eye, target }),
        perspective: Some(Perspective { lens, on: true }),
        graphics: openarchistudio_core::graphics::Graphics::for_camera(None),
        ..View3D::default_view()
    })
}

#[test]
fn saved_camera_refuses_unsupported_frames_and_invalid_geometry() {
    let mut bytes = vec![0; 156];
    bytes[39] = 9;
    bytes[41] = 131;
    bytes[43] = 3;
    bytes[90] = 1;
    bytes[91..99].copy_from_slice(&2f64.to_le_bytes());
    bytes[139..147].copy_from_slice(&60f64.to_le_bytes());
    assert!(!saved_camera(Data(&bytes)).unwrap().graphics.shows_in_3d("level"));
    for (at, value) in [(91, 0.), (91, f64::NAN), (107, 200.), (139, 0.), (139, 175.), (147, 5.)] {
        let mut bad = bytes.clone();
        bad[at..at + 8].copy_from_slice(&value.to_le_bytes());
        assert!(saved_camera(Data(&bad)).is_err(), "offset {at}");
    }
    assert!(saved_camera(Data(&bytes[..155])).is_err());
    for at in [39, 41, 90, 155] {
        let mut bad = bytes.clone();
        bad[at] ^= 1;
        assert!(saved_camera(Data(&bad)).is_err(), "offset {at}");
    }
}

fn pair(v: Data<'_>, at: usize) -> Result<[P2; 2]> {
    let [x, y, a, b] = v.point(at)?;
    require(a > x && b > y, "empty frame")?;
    Ok([P2(x, y), P2(a, b)])
}

/// Skip one versioned UTF-16 field without allocating a name we won't use.
fn after_text(v: Data<'_>, at: usize) -> Result<usize> {
    let units = v.int(at)?;
    require(v.short(at - 2)? == 1 && units <= 65536, "drawing text field")?;
    v.bytes(at + 4, 2 * units)?;
    Ok(at + 4 + 2 * units)
}

/// Font descriptors in drawing and elevation records contain three names
/// followed by a counted table. Its length depends on the selected font.
fn after_font(v: Data<'_>, first: usize) -> Result<usize> {
    let a = after_text(v, first)?;
    let b = after_text(v, a + 2)?;
    let end = after_text(v, b + 2)?;
    let count = v.int(end + 6)?;
    require(v.short(end + 4)? == 1 && count <= 65536, "drawing font table")?;
    v.bytes(end + 10, 4 * count)?;
    Ok(end + 10 + 4 * count)
}

// The placement and clipping geometry move together. Check the drawing's
// own header, as the project can also contain records saved by older builds.
pub(super) fn drawing_origin(v: Data<'_>) -> usize {
    match (v.short(39), v.short(49)) {
        (Ok(11), Ok(3)) => 91,
        (Ok(13), Ok(129)) if v.id(55) == v.id(0) => 124,
        (Ok(16), Ok(130)) if v.id(55) == v.id(0) => 134,
        (Ok(271), Ok(7)) if v.short(53) == Ok(130) && v.id(59) == v.id(0) => 138,
        _ => 120,
    }
}

/// The placement follows the clipping polygon, two point-ID tables and
/// the drawing title. The source scale is beyond a separate font record.
pub(super) struct DrawingPosition<'a> {
    v: Data<'a>,
    title: usize,
    at: usize,
}

impl<'a> DrawingPosition<'a> {
    pub(super) fn read(v: Data<'a>) -> Result<Self> {
        let polygon = drawing_origin(v) + 57;
        let corners = v.int(polygon)?;
        let arcs = v.int(polygon + 4)?;
        require(
            (4..=65536).contains(&corners) && arcs < corners && v.int(polygon + 8)? == 1 && v.int(polygon + 12)? == 0,
            "drawing polygon",
        )?;
        let end = polygon + 28 + 16 * corners + 20 * arcs;
        require(v.int(end + 4)? == corners && v.int(end + 10)? == corners + 1, "drawing polygon directory")?;
        let title = end + 93 + 8 * corners;
        let at = after_text(v, title)? + 10;
        Ok(Self { v, at, title })
    }

    pub(super) fn angle(&self) -> Result<f64> {
        Ok(openarchistudio_core::model::normalize_angle(self.v.number(self.at + 8)?.to_degrees()))
    }

    pub(super) fn magnification(&self) -> Result<f64> {
        let value = self.v.number(self.at)?;
        require(value > 0., "drawing magnification")?;
        Ok(value)
    }

    pub(super) fn cropped(&self) -> Result<bool> {
        Ok(self.v.byte(self.at + 29)? != 0)
    }

    pub(super) fn scale(&self) -> Result<f64> {
        let origin = drawing_origin(self.v);
        let font = match origin {
            91 | 124 => self.at + 63,
            _ => after_text(self.v, self.at + 34)? + 32,
        };
        let ratio = self.v.number(after_font(self.v, font)? + if matches!(origin, 120 | 134) { 60 } else { 46 })?;
        let scale = 1. / (ratio * self.magnification()?);
        require((1.0..=100000.).contains(&scale), "source scale")?;
        Ok(scale)
    }
}

/// A four-sided drawing can also be skewed. Only the entire axis-aligned
/// rectangle is already represented by the source crop.
fn drawing_polygon(v: Data<'_>, frame: [P2; 2], n: usize) -> Result<Vec<P2>> {
    let first = drawing_origin(v) + 85;
    require((4..=129).contains(&n) && v.point::<2>(first)? == v.point::<2>(first + 16 * (n - 1))?, "unsupported drawing polygon")?;
    let P2(w, h) = frame[1] - frame[0];
    let mut polygon = Vec::with_capacity(n - 1);
    for i in 0..n - 1 {
        let [x, y] = v.point(first + 16 * i)?;
        polygon.push(P2((x - frame[0].0) / w, (y - frame[0].1) / h));
    }
    if polygon.len() == 4
        && polygon.iter().all(|p| (p.0 == 0. || p.0 == 1.) && (p.1 == 0. || p.1 == 1.))
        && openarchistudio_core::geom::area(&polygon).abs() == 1.
    {
        polygon.clear();
    }
    Ok(polygon)
}

/// Linked views and drawings resolved by name use the same clipping geometry.
fn drawing_outline(v: Data<'_>, frame: [P2; 2], plan: bool) -> Result<Vec<P2>> {
    let polygon = drawing_origin(v) + 57;
    let n = v.int(polygon)?;
    Ok(if v.int(polygon + 4)? != 0 {
        require(n == 5 && v.int(polygon + 4)? == 4, "unsupported drawing arcs")?;
        require(v.0.len() >= polygon + 124 + 4 * 16, "truncated drawing arcs")?;
        let P2(w, h) = frame[1] - frame[0];
        for i in 0..4 {
            let [x, y] = v.point(polygon + 28 + 16 * i)?;
            let (x, y) = ((x - frame[0].0) / w - 0.5, (y - frame[0].1) / h - 0.5);
            let at = polygon + 124 + 16 * i;
            let start = v.int(at)?;
            require(
                (1..=4).contains(&start)
                    && v.int(at + 4)? == start + 1
                    && (v.number(at + 8)? - std::f64::consts::FRAC_PI_2).abs() < 1e-8
                    && (x.hypot(y) - 0.5).abs() < 1e-6
                    && (w - h).abs() < 0.0001,
                "noncircular drawing arcs",
            )?;
        }
        openarchistudio_core::sheet::ellipse_frame()
    } else if n != 5 || plan {
        drawing_polygon(v, frame, n)?
    } else {
        Vec::new()
    })
}

/// Whether a drawing has no frame of its own yet. Until Archicad first updates a drawing on its sheet, the record keeps
/// two inches square round the source origin at any scale, and nobody has cropped it.
pub(super) fn never_updated(v: Data<'_>) -> Result<bool> {
    const HALF: f64 = 25.4;
    let at = drawing_origin(v);
    let [lo, hi] = pair(v, at + 25)?;
    let [x, y] = v.point(at)?;
    let origin = P2(x, y);
    let placeholder = (origin - lo - P2(HALF, HALF)).length() < 0.001 && (hi - origin - P2(HALF, HALF)).length() < 0.001;
    Ok(placeholder && !DrawingPosition::read(v)?.cropped()?)
}

/// Where a plan's drawing stands on its sheet: the middle of its frame, the part of the model in it and its outline.
pub(super) fn plan_frame(v: Data<'_>, scale: f64) -> Result<(P2, [P2; 2], Vec<P2>)> {
    let at = drawing_origin(v);
    let frame = pair(v, at + 25)?;
    let [x, y] = v.point(at)?;
    let polygon = drawing_outline(v, frame, true)?;
    Ok(((frame[0] + frame[1]) * 0.5, frame.map(|p| (p - P2(x, y)) * scale), polygon))
}

#[test]
fn plan_frames_use_the_actual_outline_instead_of_the_corner_count() {
    let frame = [P2(-1000., 0.), P2(1000., 500.)];
    let outline = |corners: &[[f64; 2]]| {
        let mut bytes = vec![0; 205];
        bytes.extend(corners.iter().flatten().flat_map(|x| x.to_le_bytes()));
        bytes[177] = corners.len() as u8;
        drawing_outline(Data(&bytes), frame, true)
    };
    assert!(outline(&[[-1., 0.], [-1., 0.5], [1., 0.5], [1., 0.], [-1., 0.]]).unwrap().is_empty());
    assert_eq!(
        outline(&[[-1., 0.], [1., 0.], [0., 0.5], [-1., 0.5], [-1., 0.]]).unwrap(),
        vec![P2(0., 0.), P2(1., 0.), P2(0.5, 1.), P2(0., 1.)]
    );
    assert!(outline(&[[-1., 0.], [1., 0.], [0., 0.5], [-1., 0.5]]).is_err());
    // Four consecutive quarter arcs on a square frame make a circle.
    let mut bytes = vec![0; 301];
    bytes[177] = 5;
    bytes[181] = 4;
    for (i, (x, y)) in [(1.0_f64, 0.0_f64), (0., 1.), (-1., 0.), (0., -1.)].into_iter().enumerate() {
        let at = 205 + 16 * i;
        bytes[at..at + 8].copy_from_slice(&x.to_le_bytes());
        bytes[at + 8..at + 16].copy_from_slice(&y.to_le_bytes());
        bytes.extend((i as u32 + 1).to_le_bytes());
        bytes.extend((i as u32 + 2).to_le_bytes());
        bytes.extend(std::f64::consts::FRAC_PI_2.to_le_bytes());
    }
    let circle = drawing_outline(Data(&bytes), [P2(-1000., -1000.), P2(1000., 1000.)], true).unwrap();
    assert_eq!(circle, openarchistudio_core::sheet::ellipse_frame());
}

#[test]
fn drawing_position_follows_polygon_title_and_font_tables() {
    fn text(bytes: &mut Vec<u8>, s: &str) {
        bytes.extend(1u16.to_le_bytes());
        bytes.extend((s.encode_utf16().count() as u32).to_le_bytes());
        bytes.extend(s.encode_utf16().flat_map(u16::to_le_bytes));
    }

    for (corners, arcs, title, font, count) in [(5u32, 0u32, "", "Mono", 2u32), (5, 4, "Key", "", 0), (7, 0, "Room ⓵", "Display", 5)] {
        let end = 205 + 16 * corners as usize + 20 * arcs as usize;
        let mut bytes = vec![0; end + 91 + 8 * corners as usize];
        bytes[177..181].copy_from_slice(&corners.to_le_bytes());
        bytes[181..185].copy_from_slice(&arcs.to_le_bytes());
        bytes[185] = 1;
        bytes[end + 4..end + 8].copy_from_slice(&corners.to_le_bytes());
        bytes[end + 10..end + 14].copy_from_slice(&(corners + 1).to_le_bytes());
        text(&mut bytes, title);
        bytes.extend([0; 10]);
        let at = bytes.len();
        bytes.extend(2f64.to_le_bytes());
        bytes.extend(std::f64::consts::FRAC_PI_2.to_le_bytes());
        bytes.extend([0; 16]);
        bytes[at + 29] = 1;
        text(&mut bytes, "Ref");
        bytes.extend([0; 30]);
        for label in [font, "", "Regular"] {
            text(&mut bytes, label);
        }
        bytes.extend([0; 4]);
        bytes.extend(1u16.to_le_bytes());
        bytes.extend(count.to_le_bytes());
        bytes.extend((0..count).flat_map(u32::to_le_bytes));
        bytes.extend([0; 60]);
        bytes.extend(0.005f64.to_le_bytes());
        let position = DrawingPosition::read(Data(&bytes)).unwrap();
        assert_eq!(position.magnification().unwrap(), 2.);
        assert_eq!(position.angle().unwrap(), 90.);
        assert!(position.cropped().unwrap());
        assert_eq!(position.scale().unwrap(), 100.);
        for (start, version, fields) in [(91, 11_u16, 3_u16), (124, 13, 129), (134, 16, 130), (138, 271, 7)] {
            let mut older = vec![0; start];
            older[39..41].copy_from_slice(&version.to_le_bytes());
            older[49..51].copy_from_slice(&fields.to_le_bytes());
            if start == 138 {
                older[53] = 130;
            }
            older.extend_from_slice(&bytes[120..at + 31]);
            if matches!(start, 134 | 138) {
                older.extend_from_slice(&bytes[at + 31..at + 44]);
            }
            older.extend_from_slice(&bytes[at + 44..bytes.len() - 68]);
            older.extend([0; 46]);
            if start == 134 {
                older.extend([0; 14]);
            }
            older.extend(0.005f64.to_le_bytes());
            let position = DrawingPosition::read(Data(&older)).unwrap();
            assert_eq!(position.angle().unwrap(), 90.);
            assert_eq!(position.scale().unwrap(), 100.);
        }
        bytes.pop();
        assert!(DrawingPosition::read(Data(&bytes)).unwrap().scale().is_err());
        bytes[177..181].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(DrawingPosition::read(Data(&bytes)).is_err());
    }
}

fn read(db: &Records, id: Id, folder: &str) -> Result<(SourceView, Option<i32>, Id)> {
    let node = db.get(id);
    let source = db.one(node, "view-source")?;
    let options = navigator::options(db, id)?;
    let mut name = if db.is(id, "navigator-clone") { node.text(65 + 2 * node.int(58)?)? } else { node.text(63)? };
    let mut code = String::new();
    let mut level = None;
    let (kind, base) =
        ["story", "sheet-index", "document-3d", "interior-source", "worksheet", "projection-3d", "elevation-source", "section-source"]
            .into_iter()
            .find_map(|k| db.link(source, k).ok().map(|b| (k, b)))
            .ok_or("view source")?;
    let v = db.get(base);
    let kind = if kind == "projection-3d" {
        match v.byte(56)? {
            0 => "perspective",
            1 => "axonometry",
            _ => return Err("unsupported 3D view source".into()),
        }
    } else {
        kind
    };
    let mut document = base;
    let label = match kind {
        "story" => {
            let floor = i32::from(v.short(60)? as i16);
            level = Some(floor);
            code = format!("{}.", floor + 1);
            v.text(64)?
        }
        "sheet-index" => v.text(83)?,
        "document-3d" => {
            code = v.text(59)?;
            v.text(65 + 2 * v.int(59)?)?
        }
        "interior-source" => {
            code = v.text(66 + 2 * v.int(60)?)?;
            v.text(60)?
        }
        "elevation-source" | "section-source" => {
            let (database, marker) = if kind == "section-source" { ("section-db", "section") } else { ("elevation-db", "elevation") };
            let owner = db.one(v, database)?;
            // Saved views share the marker's document but keep their own IDs.
            document = db.link(db.one(owner, "interior-plane")?, marker)?;
            code = owner.text(69 + 2 * owner.int(63)?)?;
            owner.text(63)?
        }
        "worksheet" => {
            code = v.text(61)?;
            v.text(67 + 2 * v.int(61)?)?
        }
        "perspective" => "Perspective".into(),
        _ => "Axonometry".into(),
    };
    if name.trim().is_empty() {
        name = label;
    }
    let get = |kind| db.one(options, kind).and_then(|v| v.text(53)).unwrap_or_default();
    let scale = db.one(options, "view-scale")?.int(47)? as f64;
    require((1.0..=100000.).contains(&scale), "saved scale")?;
    let zoom = db.one(options, "view-zoom").ok().filter(|v| v.byte(47) == Ok(1)).and_then(|v| pair(v, 90).ok());
    Ok((
        SourceView {
            id: native_guid(id),
            source: native_guid(document),
            name,
            folder: folder.into(),
            code,
            kind: kind.into(),
            scale,
            zoom,
            layers: get("view-layers"),
            pens: get("view-pens"),
            model_options: get("view-model"),
            model_options_id: library::combination_id(db, options).map(native_guid),
            overrides: get("view-overrides"),
            dimensions: get("view-dimensions"),
            renovation: get("view-renovation"),
            placements: Vec::new(),
        },
        level,
        base,
    ))
}

// AC27 stores a fixed point directly. A model snap has an additional
// reference whose final link table can also indicate a deleted host.
#[derive(Clone, Copy)]
enum Snap {
    Fixed,
    Model(openarchistudio_core::ids::Guid),
    Lost(DimensionWitnessSource),
    Unknown,
}

impl Snap {
    fn source(self) -> Option<DimensionWitnessSource> {
        match self {
            Self::Fixed => Some(DimensionWitnessSource::Independent),
            // A local ID is not a permanent source reference. The span
            // stays detached and the report calls the point unresolved.
            Self::Lost(DimensionWitnessSource::MissingElement { reference, .. }) if reference.pending().is_some() => None,
            Self::Lost(DimensionWitnessSource::MissingVertex { element, .. }) if element.pending().is_some() => None,
            Self::Lost(source) => Some(source),
            Self::Model(_) | Self::Unknown => None,
        }
    }
}
/// A section is bounded by the two ends of the sight line, its depth
/// line, and the lower and upper limits. The view's x is the coordinate
/// along the right vector in project space, not distance from the left end.
#[derive(Clone, Copy)]
pub(super) struct Elevation {
    right: [f64; 3],
    near: P2,
    clip: openarchistudio_core::model::SectionBox,
}

impl Elevation {
    fn read(b: Data<'_>) -> Result<Self> {
        // Three independent text styles and a list of pens precede
        // the height range. A long typeface name moves all three lines.
        let identifier = match (b.short(43)?, b.short(45)?) {
            (4, 130) => Some(124),
            (130, 3) => Some(110),
            _ => None,
        };
        if let Some(id) = identifier {
            require(b.int(id)? <= 65536, "elevation id length")?;
            let mut cursor = id + 10 + 2 * b.int(id)?;
            for _ in 0..3 {
                require(b.short(cursor - 2)? == 1 && b.int(cursor)? <= 65536, "elevation text style")?;
                cursor += 6 + 2 * b.int(cursor)?;
            }
            let pens = b.int(cursor + 4)?;
            require(b.short(cursor + 2)? == 1 && pens <= 4096, "elevation pen count")?;
            let first = cursor + 118 + 4 * pens;
            for at in [first, first + 38, first + 76] {
                require(b.short(at - 6)? == 1 && b.int(at - 4)? == 2, "elevation plane endpoints")?;
            }
            // The final pair describes the full height. A limited elevation
            // stores its own bottom and top immediately before the range flag.
            let heights = match b.byte(first - 77)? {
                0 => b.point(first - 22)?,
                1 => b.point(first - 93)?,
                _ => return Err("unsupported elevation height range".into()),
            };
            return Self::from_planes(b.point(first)?, b.point(first + 76)?, heights);
        }
        let extra = if b.short(43)? == 131 { 4 } else { 0 };
        let [x, y, a, z] = b.point(390 + extra)?;
        let [p, q, c, d] = b.point(466 + extra)?;
        let [lo, hi] = b.point(297)?;
        Self::from_planes([x, y, a, z], [p, q, c, d], [lo, hi])
    }
    fn from_planes([x, y, a, z]: [f64; 4], [p, q, c, d]: [f64; 4], [lo, hi]: [f64; 2]) -> Result<Self> {
        let delta = P2(p - x, q - y);
        let width = (a - x).hypot(z - y);
        let depth = delta.0.hypot(delta.1);
        require(width > 0.1 && depth > 0.1 && hi > lo, "invalid elevation volume")?;
        require(
            (P2(c - a, d - z) - delta).length() < 0.1 && delta.dot(P2(a - x, z - y)).abs() < 0.01 * width * depth,
            "invalid elevation direction",
        )?;
        // Section boxes in the native scene are axis-aligned. Use the tight
        // enclosing box here, with the original element set and projection.
        // The end plane may be drawn directly on a cabinet facade. Rounded
        // insertion points and rotations differ by a few microns.
        // Keep the specified storey heights exact. A vertical margin
        // would expose a strip of the back wall above a flush cabinet.
        let tolerance = 0.05;
        let min = [x.min(a).min(p).min(c) - tolerance, y.min(z).min(q).min(d) - tolerance, lo];
        let max = [x.max(a).max(p).max(c) + tolerance, y.max(z).max(q).max(d) + tolerance, hi];
        Ok(Self {
            right: [delta.1 / depth, -delta.0 / depth, 0.],
            near: P2(x, y),
            clip: openarchistudio_core::model::SectionBox { min, max, on: true },
        })
    }
    /// An exterior elevation can keep a depth line inside the set of
    /// walls actually projected by its source document. A wall cut by
    /// that line is not evidence that the view extends beyond it.
    fn recover_depth(&mut self, walls: impl Iterator<Item = ([P2; 4], (f64, f64))>) -> bool {
        let [rx, ry, _] = self.right;
        let (axis, sign) = if ry.abs() < 1e-10 {
            (1, rx.signum())
        } else if rx.abs() < 1e-10 {
            (0, -ry.signum())
        } else {
            return false;
        };
        let station = 1 - axis;
        let (min, max) = (self.clip.min, self.clip.max);
        let far = if sign < 0. { -min[axis] } else { max[axis] };
        let mut limit = far;
        let mut beyond = false;
        for (corners, (base, top)) in walls {
            if base >= max[2] || top <= min[2] {
                continue;
            }
            let xy = corners.map(|P2(x, y)| [x, y]);
            if xy.iter().all(|p| p[station] <= min[station]) || xy.iter().all(|p| p[station] >= max[station]) {
                continue;
            }
            beyond |= xy.iter().all(|p| sign * p[axis] > far);
            for p in xy {
                limit = limit.max(sign * p[axis]);
            }
        }
        if beyond {
            if sign < 0. {
                self.clip.min[axis] = -limit - 0.05;
            } else {
                self.clip.max[axis] = limit + 0.05;
            }
        }
        beyond
    }
    fn project_back(self, [s, h]: [f64; 2]) -> [f64; 3] {
        let r = P2(self.right[0], self.right[1]);
        let p = self.near + r * (s - self.near.dot(r));
        [p.0, p.1, h]
    }

    // A vertex reference identifies a corner in the model. In an
    // elevation only its station survives projection onto the paper.
    fn corner_axis(self, corner: P2, origin: [f64; 3]) -> Option<P2> {
        let u = P2(self.right[0], self.right[1]);
        (u.dot(corner - P2(origin[0], origin[1])).abs() < 0.001).then_some(u)
    }
}

#[test]
fn interior_plane_follows_variable_style_names_and_pen_lists() {
    for (id, pens) in [(110, 3), (124, 9)] {
        let mut b = vec![0; id + 14];
        if id == 110 {
            b[43] = 130;
            b[45] = 3;
        } else {
            b[43] = 4;
            b[45] = 130;
        }
        b[id] = 3;
        for value in ["Room", "", "Section"] {
            b.extend([1, 0]);
            b.extend((value.len() as u32).to_le_bytes());
            b.extend(value.encode_utf16().flat_map(u16::to_le_bytes));
        }
        let end = b.len();
        let first = end + 120 + 4 * pens;
        b.resize(first + 108, 0);
        b[end + 4] = 1;
        b[end + 6] = pens as u8;
        b[first - 14..first - 6].copy_from_slice(&2.75_f64.to_le_bytes());
        for i in 0..3 {
            let at = first + 38 * i;
            b[at - 6] = 1;
            b[at - 4] = 2;
            for (j, x) in [0., i as f64, 4., i as f64].into_iter().enumerate() {
                b[at + 8 * j..at + 8 * j + 8].copy_from_slice(&x.to_le_bytes());
            }
        }
        let plane = Elevation::read(Data(&b)).unwrap();
        assert_eq!(plane.right, [1., 0., 0.]);
        assert_eq!(plane.clip.max[2], 2750.);
        b[first - 77] = 1;
        b[first - 93..first - 85].copy_from_slice(&0.25_f64.to_le_bytes());
        b[first - 85..first - 77].copy_from_slice(&2.5_f64.to_le_bytes());
        let limited = Elevation::read(Data(&b)).unwrap();
        assert_eq!([limited.clip.min[2], limited.clip.max[2]], [250., 2500.]);
        b[first - 77] = 2;
        assert!(Elevation::read(Data(&b)).is_err());
        b[first - 77] = 0;
        b[first + 34] = 3;
        assert!(Elevation::read(Data(&b)).is_err());
    }
}

pub(super) fn projection_owner(db: &Records, v: Data<'_>) -> Result<Id> {
    db.link(v, "document-db")
        .or_else(|_| db.link(v, "interior-db"))
        .or_else(|_| db.link(v, "elevation-db"))
        .or_else(|_| db.link(v, "worksheet-db"))
}

pub(super) fn linked_model(db: &Records, r: Data<'_>) -> Option<openarchistudio_core::ids::Guid> {
    for back in [149, 116, 17, 50] {
        if let Some(i) = r.0.len().checked_sub(back)
            && let Ok(id) = r.id(i)
            && [
                "floor",
                "object",
                "wall",
                "column",
                "beam",
                "roof",
                "window",
                "door",
                "morph",
                "stair",
                "shell",
                "railing",
                "multi-roof",
                "curtain-wall",
                "opening",
            ]
            .iter()
            .any(|k| db.is(id, k))
        {
            return Some(native_guid(id));
        }
    }
    // A segment projection names the segment in the normal link slot.
    // The parent is in the extended trailer after the drawing data. Check
    // the reverse link before using it as a witness or elevation member.
    let tail = r.0.len().checked_sub(361)?;
    if r.0.get(104..108)? != [1, 0, 9, 1] || 112usize.checked_add(r.int(108).ok()?)? != tail {
        return None;
    }
    let parent = r.id(tail + 16).ok()?;
    let part = r.id(tail + 245).ok()?;
    if (db.is(parent, "column") && db.is(part, "colseg")
        || db.is(parent, "beam") && db.is(part, "beamseg")
        || db.is(parent, "object") && db.contains_record(part))
        && db.get(parent).0.windows(16).any(|v| v == part.to_be_bytes())
    {
        return Some(native_guid(parent));
    }
    None
}

// The AC27 polygon keeps vertex identities after the contour end indices.
// A slab can be cut into several pieces without changing its element GUID.
// Reusing the nearest corner then silently dimensions the wrong piece.
fn slab_vertices(v: Data<'_>) -> Option<BTreeMap<usize, P2>> {
    let shift = 2 * v.int(110).ok()?;
    let read = |at: usize| -> Result<BTreeMap<usize, P2>> {
        let (n, arcs, k) = (v.int(at)?, v.int(at + 4)?, v.int(at + 8)?);
        require((4..=65536).contains(&n) && arcs <= n && (1..=n / 4).contains(&k), "slab contours")?;
        let points = at + 28;
        let ends = points + 16 * n + if arcs == 0 { 0 } else { 16 * (arcs + 1) };
        let ids = ends + 4 * k + 14;
        require(v.int(ends)? == 0 && v.int(ids - 8)? == n + 1 && v.int(ids - 4)? == 0, "slab vertex table")?;
        let mut start = 0;
        let mut vertices = BTreeMap::new();
        for j in 1..=k {
            let end = v.int(ends + 4 * j)?;
            require(end >= start + 4 && end <= n, "slab contour")?;
            require(v.int(ids + start * 4)? == v.int(ids + (end - 1) * 4)?, "slab vertex closure")?;
            for i in start..end - 1 {
                let key = v.int(ids + 4 * i)?;
                let [x, y] = v.point(points + 16 * i)?;
                require(key != 0 && vertices.insert(key, P2(x, y)).is_none(), "slab vertex identity")?;
            }
            start = end;
        }
        require(start == n, "slab vertex count")?;
        Ok(vertices)
    };
    read(shift + 323).or_else(|_| read(shift + 427)).ok()
}

// This witness variant names a 3D vertex. Projected sections and arbitrary
// points on faces use other reference systems and must not be discarded.
fn vertex_key(w: Data<'_>) -> Option<usize> {
    let at = w.0.len().checked_sub(143)?;
    if at < 2 || w.short(at - 2).ok()? != 1 || w.short(at + 4).ok()? != 135 {
        return None;
    }
    w.int(at).ok().filter(|&key| key != 0)
}

// A point without a model reference may also be an unsupported snap.
// Only the short point record with its independent flag set is explicit.
fn independent_point(data: Data<'_>) -> bool {
    data.0.len() == 304 && data.short(163) == Ok(7) && data.byte(165) == Ok(1)
}

// Independent picks store drawing coordinates just before their
// spatial coordinates. Its cached position can refer to an older pick,
// even the project origin. Use the independent coordinates only if they
// project onto this exact station and the cached ones do not.
fn fixed_drawing_origin(w: Data<'_>, at: [f64; 3], along: [f64; 3], saved: [f64; 3], plane: Option<Elevation>) -> [f64; 3] {
    use openarchistudio_core::view3d::{dot, sub};
    let aligned = |p| dot(sub(p, at), along).abs() < 0.001;
    if aligned(saved) {
        return saved;
    }
    let Ok([x, y]) = w.point(108) else { return saved };
    // In a section or elevation these numbers are the station along
    // the drawing and its height. Compare in the same frame as the ends.
    let pick = plane.map_or([x, y, 0.], |p| p.project_back([x, y]));
    if aligned(pick) { pick } else { saved }
}

#[test]
fn fixed_plan_origin_uses_the_independent_pick_on_the_dimension_station() {
    let mut bytes = [0; 304];
    bytes[163..166].copy_from_slice(&[7, 0, 1]);
    bytes[108..116].copy_from_slice(&1.925_f64.to_le_bytes());
    bytes[116..124].copy_from_slice(&0.82_f64.to_le_bytes());
    let w = Data(&bytes);
    assert!(independent_point(w));
    let pick = [1925., 820., 0.];
    assert_eq!(fixed_drawing_origin(w, [1925., 1700., 0.], [1., 0., 0.], [0.; 3], None), pick);
    assert_eq!(fixed_drawing_origin(w, [2300., 820., 0.], [0., 1., 0.], [2300., 760., 0.], None), pick);
    assert_eq!(fixed_drawing_origin(w, [1125., 1420., 0.], [0.6, 0.8, 0.], [0.; 3], None), pick);
}

#[test]
fn exterior_depth_needs_a_whole_projected_wall_beyond_the_far_line() {
    let wall = |x, y| ([P2(x, y), P2(x + 200., y), P2(x + 200., y + 100.), P2(x, y + 100.)], (0., 3000.));
    let mut v = Elevation::from_planes([0., 0., 0., 5000.], [-800., 0., -800., 5000.], [0., 3200.]).unwrap();
    let mut clip = v.clip;
    let above = (wall(-9000., 500.).0, (4000., 5000.));
    let outside = [wall(200., 100.), wall(-950., 200.), wall(-7000., -400.), above];
    assert!(!v.recover_depth(outside.into_iter()));
    assert_eq!(v.clip, clip);
    assert!(v.recover_depth(outside.into_iter().chain([wall(-3200., 500.), wall(-2000., 600.)])));
    clip.min[0] = -3200.05;
    assert_eq!(v.clip, clip);
    assert!(!v.recover_depth([wall(-3200., 500.)].into_iter()));

    let mut v = Elevation::from_planes([0., 0., 5000., 0.], [0., 800., 5000., 800.], [0., 3200.]).unwrap();
    let mut clip = v.clip;
    assert!(v.recover_depth([wall(100., 1200.)].into_iter()));
    clip.max[1] = 1300.05;
    assert_eq!(v.clip, clip);
    let mut oblique = Elevation::from_planes([0., 0., 500., 500.], [-400., 400., 100., 900.], [0., 3200.]).unwrap();
    assert!(!oblique.recover_depth([wall(100., 1200.)].into_iter()));
}

#[test]
fn fixed_section_origin_uses_station_and_height_in_the_drawing_plane() {
    let p = Elevation::from_planes([400., 600., 400., 6600.], [-600., 600., -600., 6600.], [-500., 4500.]).unwrap();
    let mut bytes = [0; 304];
    bytes[163..166].copy_from_slice(&[7, 0, 1]);
    bytes[108..116].copy_from_slice(&3.25_f64.to_le_bytes());
    bytes[116..124].copy_from_slice(&1.5_f64.to_le_bytes());
    let saved = p.project_back([0., 0.]);
    let target = [400., 3250., 1500.];
    assert_eq!(p.corner_axis(P2(150., 3250.0002), target), Some(P2(0., 1.)));
    assert_eq!(p.corner_axis(P2(400., 3250.01), target), None);
    for (end, axis) in [([3250., 2300.], [0., 1., 0.]), ([4000., 1500.], [0., 0., 1.])] {
        let at = p.project_back(end);
        assert_eq!(fixed_drawing_origin(Data(&bytes), at, axis, saved, Some(p)), target);
        let other = p.project_back([3300., 1600.]);
        assert_eq!(fixed_drawing_origin(Data(&bytes), other, axis, saved, Some(p)), saved);
    }
}

#[test]
fn fixed_plan_origin_preserves_a_valid_zero_and_rejects_an_unrelated_pick() {
    let mut bytes = [0; 304];
    bytes[163..166].copy_from_slice(&[7, 0, 1]);
    bytes[116..124].copy_from_slice(&0.82_f64.to_le_bytes());
    let w = Data(&bytes);
    let along = [1., 0., 0.];
    assert_eq!(fixed_drawing_origin(w, [0., 444., 0.], along, [0.; 3], None), [0.; 3]);
    let old = [21., 34., 0.];
    assert_eq!(fixed_drawing_origin(w, [12., 444., 0.], along, old, None), old);
    assert_eq!(fixed_drawing_origin(w, [0., 444., 0.], [0.; 3], old, None), old);
    assert_eq!(fixed_drawing_origin(Data(&[]), [0., 444., 0.], along, old, None), old);
}

// A section may still remember a source element after losing its model
// link. Only the simple object and slab layouts have been verified.
// These fields describe the old projection and never supply a live snap.
fn recorded_parent(r: Data<'_>) -> Option<(&'static str, Id)> {
    if !matches!(r.short(47).ok()?, 130 | 131)
        || r.short(49).ok()? != 3
        || r.id(53).ok()? != r.id(0).ok()?
        || r.short(69).ok()? != 6
        || r.bytes(104, 4).ok()? != [1, 0, 9, 1]
    {
        return None;
    }
    // The reader has already removed the AC30 section directory.
    let at = 112_usize.checked_add(r.int(108).ok()?)?;
    if at <= 112 || at.checked_add(48 + 116)? > r.0.len() || r.id(at + 16).ok()? != 0 {
        return None;
    }
    let kind @ ("floor" | "object") = rof::role(r.id(at).ok()?)? else { return None };
    Some((kind, r.id(at + 32).ok()?))
}

pub(super) fn missing_source(db: &Records, reference: openarchistudio_core::ids::Guid) -> DimensionWitnessSource {
    let source = || {
        let id = native_guid(reference.as_u128()).as_u128();
        if !db.is(id, "document-element") {
            return None;
        }
        let (kind, owner) = recorded_parent(db.get(id))?;
        let guid = native_guid(owner);
        if guid.pending().is_some() || db.contains_record(owner) {
            return None;
        }
        match kind {
            "object" => Some(DimensionSourceOwner::Object(guid)),
            "floor" => Some(DimensionSourceOwner::Floor(guid)),
            _ => None,
        }
    };
    DimensionWitnessSource::MissingElement { reference, recorded: source() }
}

// Relation tag shared by the witness and the list in its projection.
const WITNESS_LINK: Id = 0xfbc46b3834ea874280674f16b966b7af;

/// Read the typed relation backwards from the document link. One optional
/// group changes the trailer size. A singleton has no count. Bound the work
/// per diagnostic even for a record full of repeated witness IDs.
fn lists_witness(db: &Records, r: Data<'_>, witness: Id) -> Option<bool> {
    let n = r.0.len();
    let mut at = [166, 133].into_iter().find_map(|tail| {
        let start = n.checked_sub(tail)?;
        (r.byte(start + 33).ok()? == 0x12
            && r.id(start + 34).ok()? == 0xd1895284f49c9b4c9180744cbf6834f9
            && db.is(r.id(start + 50).ok()?, "document-db"))
        .then_some(start)
    })?;
    let mut found = 0;
    for count in 1..=db.ids("witness").len().min(4096) {
        at = at.checked_sub(16)?;
        let item = r.id(at).ok()?;
        if !db.is(item, "witness") {
            return None;
        }
        found += usize::from(item == witness);
        let head = at.checked_sub(if count == 1 { 17 } else { 21 })?;
        if r.id(head + 1).ok()? != WITNESS_LINK {
            continue;
        }
        let size = head.checked_sub(6)?;
        let header = if count == 1 { r.byte(head).ok()? == 0x11 } else { r.byte(head).ok()? == 1 && r.int(head + 17).ok()? == count };
        return Some(header && found == 1 && r.short(size + 4).ok()? == 1 && r.int(size).ok()? == n - head + 2);
    }
    None
}

/// Preserve a missing vertex's exact projection as evidence on a detached dimension.
/// Never substitute an ordinal, an edge ID, or a nearby vertex.
pub(super) fn missing_vertex(
    db: &Records,
    witness: openarchistudio_core::ids::Guid,
    element: openarchistudio_core::ids::Guid,
    vertex: u32,
) -> DimensionWitnessSource {
    let projection = || {
        let key = native_guid(witness.as_u128()).as_u128();
        let owner = native_guid(element.as_u128()).as_u128();
        if !db.is(key, "witness") || !db.is(owner, "floor") {
            return None;
        }
        let w = db.get(key);
        // Both verified record layouts normalize to this size.
        if w.0.len() != 349 {
            return None;
        }
        let start = w.0.len() - 67;
        if vertex_key(w)? != vertex as usize || w.byte(start).ok()? != 0x12 || w.id(start + 1).ok()? != WITNESS_LINK {
            return None;
        }
        let id = w.id(start + 17).ok()?;
        if !db.is(id, "document-element") || db.link(w, "document-element").ok()? != id {
            return None;
        }
        let r = db.get(id);
        let guid = native_guid(id);
        (guid.pending().is_none()
            && recorded_parent(r)? == ("floor", owner)
            && linked_model(db, r)? == element
            && lists_witness(db, r, key)?)
        .then_some(guid)
    };
    DimensionWitnessSource::MissingVertex { element, vertex, reference: projection() }
}

fn witness_fields(v: Data<'_>) -> Result<Data<'_>> {
    if v.short(51)? == 4 && v.short(53)? == 130 { earlier::Layout::graphic(v, 53) } else { Ok(v) }
}

fn snap(db: &Records, w: Id) -> Snap {
    let Ok(reference) = db.link(db.get(w), "document-element") else {
        for kind in
            ["wall", "floor", "column", "beam", "door", "window", "object", "morph", "roof", "stair", "opening", "hatch", "line", "arc"]
        {
            if let Ok(id) = db.link(db.get(w), kind) {
                return Snap::Model(native_guid(id));
            }
        }
        return if witness_fields(db.get(w)).is_ok_and(independent_point) { Snap::Fixed } else { Snap::Unknown };
    };
    let r = db.get(reference);
    if let Some(g) = linked_model(db, r) {
        return Snap::Model(g);
    }
    // With no remaining group link, the document index can be the
    // last record and the database moves one or two links to the left.
    if r.0.len() >= 116
        && [17, 50, 83].into_iter().any(|back| {
            r.id(r.0.len() - back).is_ok_and(|id| {
                db.is(id, "document-db") || db.is(id, "interior-db") || db.is(id, "elevation-db") || db.is(id, "section-db")
            })
        })
    {
        Snap::Lost(missing_source(db, native_guid(reference)))
    } else {
        Snap::Unknown
    }
}

#[derive(Default)]
struct Number {
    name: String,
    pen: Option<u8>,
    value: Option<String>,
    label: Option<[f64; 2]>,
}

// The frame and marker precede a revision-dependent block. Keep offsets
// relative to the normal for all the fit and extension flags after it.
fn dimension_fields(v: Data<'_>, wide: bool) -> Result<(Data<'_>, Data<'_>)> {
    let (main, normal) = if wide {
        let fields = earlier::Layout::graphic(v, 51)?;
        let at = match v.short(39)? {
            9 => 310,
            10 => 324,
            _ => return Err("unsupported dimension revision".into()),
        };
        (fields, at)
    } else {
        (v, 325)
    };
    // Spot levels use only the common header. Defer checking the normal
    // until a segment actually needs it.
    Ok((main, Data(main.0.get(normal..).unwrap_or_default())))
}

fn lettering(t: Data<'_>, wide: bool) -> Result<(usize, usize)> {
    // Three counted font names and a list of style indices precede the
    // optional literal replacement. Some labels have a third relation.
    let mut at = 118;
    for _ in 0..3 {
        at += 6 + 2 * t.int(at)?;
    }
    if !wide {
        return Ok((at + 15, t.0.len().checked_sub(162).ok_or("short dimension lettering")?));
    }
    let count = t.int(at + 4)?;
    require(count <= 4096, "dimension text styles")?;
    let tail = [69, 102]
        .into_iter()
        .find_map(|links| {
            let start = t.0.len().checked_sub(links + 4)?;
            if t.int(start) != Ok(links) || t.short(start + 4) != Ok(1) {
                return None;
            }
            start.checked_sub(89)
        })
        .ok_or("dimension text links")?;
    Ok((at + 11 + 4 * count, tail))
}

#[test]
fn wide_dimension_keeps_marker_and_plane_in_their_own_blocks() {
    for (revision, normal) in [(9, 324), (10, 338)] {
        let mut bytes = vec![0; normal + 32];
        bytes[39] = revision;
        bytes[49] = 4;
        bytes[51] = 130;
        bytes[53] = 3;
        bytes[73] = 8;
        bytes[234] = 22;
        bytes[normal..normal + 8].copy_from_slice(&(-1_f64).to_le_bytes());
        bytes[normal + 24] = 2;
        let (fields, settings) = dimension_fields(Data(&bytes), true).unwrap();
        assert_eq!(fields.short(220).unwrap(), 22);
        assert_eq!(settings.number(0).unwrap(), -1.);
        assert_eq!(settings.int(24).unwrap(), 2);
        bytes[57] = 1;
        assert!(dimension_fields(Data(&bytes), true).is_err());
    }
}

#[test]
fn dimension_lettering_follows_variable_style_and_relation_counts() {
    for (styles, links) in [(2, 69), (6, 102)] {
        let literal = 118 + 3 * 6 + 11 + 4 * styles;
        let tail = literal + 4 + 55;
        let mut bytes = vec![0; tail + 89 + 4 + links];
        bytes[140] = styles as u8;
        bytes[tail + 89] = links as u8;
        bytes[tail + 93] = 1;
        assert_eq!(lettering(Data(&bytes), true).unwrap(), (literal, tail));
        bytes.pop();
        assert!(lettering(Data(&bytes), true).is_err());
    }
}

fn read_number(db: &Records, record: Data<'_>, settings: Data<'_>, last: Id, m: &mut Model) -> Result<Number> {
    let t = db.one(db.get(last), "witness-text")?;
    let wide = t.short(47)? == 4;
    let t = if wide { earlier::Layout::graphic(t, 49)? } else { t };
    let size = round(t.number(100)?);
    let font = t.text(118)?;
    let (at, tail) = lettering(t, wide)?;
    let literal = t.text(at)?;
    require(literal.chars().count() <= openarchistudio_core::dims::MAX_DIM_TEXT, "dimension text length")?;
    let i = at + 4 + 2 * t.int(at)?;
    let number = |n| u8::try_from(n).ok().filter(|&p| p != 0);
    let pen = number(record.short(162)?);
    let marker = number(record.short(220)?);
    let text = number(t.short(i)?);
    let label = if t.byte(i + 3)? == 1 { Some(t.point(i + 30)?) } else { None };
    // The local placement block is optional and can include a leader.
    // Font metrics, frame and background are in the fixed tail after it.
    require(tail >= i, "short dimension lettering")?;
    let face = t.byte(108)?;
    let framed = t.byte(tail + 7)? == 1;
    let opaque = t.byte(tail + 8)? == 1;
    let frame_number = if framed { number(t.short(tail + 9)?).unwrap_or_default() } else { 0 };
    let background_number = if opaque { number(t.short(tail + 11)?).unwrap_or_default() } else { 0 };
    let width_factor = round(t.number(tail + 69)?);
    let tracking = round(t.number(tail + 77)?);
    let horizontal_text = record.byte(223)? == 1;
    // AC27 stores 1.25 for a 1 mm slash and 2.5 for a 1 mm dot.
    // A native diagonal is measured along the stroke.
    let height = round(record.number(149)? * 0.8);
    use openarchistudio_core::dims::Tick;
    let (tick, tick_size) = match record.byte(161)? {
        0 => (Tick::Crossbar, height),
        1 => (Tick::Ring, height),
        2 => (Tick::HalfDiagonal, height * std::f64::consts::SQRT_2),
        3 => (Tick::NotchedOpenArrow, height),
        4 => (Tick::NotchedHollowArrow, height),
        5 => (Tick::NotchedArrow, height),
        6 => (Tick::Diagonal, height * std::f64::consts::SQRT_2),
        7 => (Tick::CrossedRing, height),
        8 => (Tick::WideOpenArrow, height),
        9 => (Tick::WideHollowArrow, height),
        10 => (Tick::WideArrow, height),
        11 => (Tick::Dot, height),
        12 => (Tick::Target, height),
        13 => (Tick::Chevron, height),
        14 => (Tick::OpenArrow, height),
        15 => (Tick::HollowArrow, height),
        16 => (Tick::Arrow, height),
        17 => (Tick::RightAngle, height),
        code => return Err(format!("unknown dimension marker {code}")),
    };
    let w = witness_fields(db.get(last))?;
    let mode = w.byte(156)?;
    let distance = w.mm(148)?;
    use openarchistudio_core::dims::Witness;
    let witness = match mode {
        0 => Witness::Hidden,
        1 => Witness::Short,
        2 => Witness::GapToElement,
        3 => Witness::Fixed,
        _ => return Err(format!("unknown dimension witness mode {mode}")),
    };
    let marker_number = marker.filter(|p| Some(*p) != pen).unwrap_or_default();
    let text_number = text.filter(|p| Some(*p) != pen).unwrap_or_default();
    let position = record.byte(222)?;
    let text_only = record.byte(116)? == 1;
    let text_position = match position {
        1 => openarchistudio_core::dims::TextPosition::Inline,
        2 => openarchistudio_core::dims::TextPosition::Below,
        _ => openarchistudio_core::dims::TextPosition::Above,
    };
    use openarchistudio_core::dims::TextFit;
    let text_fit = match settings.int(24)? {
        0 => TextFit::Classic,
        1 => TextFit::Flexible,
        2 => TextFit::Centred,
        10 => TextFit::None,
        _ => TextFit::Flexible,
    };
    let shift_neighbours = settings.byte(28)? == 1;
    let allow_below = settings.byte(29)? == 1;
    let overlap_markers = settings.byte(30)? == 1;
    let extend = settings.byte(31)? == 0;
    let title = format!("{font} {size}");
    let style = openarchistudio_core::dims::DimensionType {
        font,
        text_size: size,
        tick,
        tick_size,
        bold: face & 1 != 0,
        italic: face & 2 != 0,
        underline: face & 4 != 0,
        width_factor,
        tracking,
        horizontal_text,
        framed,
        frame_number,
        background_number,
        line_extension: if extend { height * 0.75 } else { 0. },
        text_fit,
        shift_neighbours,
        allow_below,
        overlap_markers,
        marker_number,
        text_number,
        text_position,
        text_only,
        witness,
        witness_length: if witness == Witness::Fixed { distance } else { 5. },
        witness_gap: if witness == Witness::GapToElement { distance } else { 0. },
        witness_extension: height * 0.9375,
        text_offset: 0.4,
        background: if opaque {
            openarchistudio_core::dims::Background::Opaque
        } else {
            openarchistudio_core::dims::Background::Transparent
        },
        ..Default::default()
    };
    style.check(&title)?;
    require(m.dimension_types.len() < 4096, "dimension types limit")?;
    let name = content::named(&mut m.dimension_types, &title, &style);
    Ok(Number { name, pen, label, value: (!literal.is_empty()).then_some(literal) })
}

/// The view a document's dimensions go in, its scale and the elevation it looks at.
type DimensionSource = (openarchistudio_core::ids::Guid, f64, Option<Elevation>);

// Section stations in the project file are measured along the view's
// right vector from project zero. The native section starts at its line's
// first end. Keep the same world coordinates for all its saved views.
fn section_dimensions(db: &Records, m: &Model, key: Id) -> Option<DimensionSource> {
    let plane = db.one(db.get(key), "interior-plane").ok()?;
    let marker = native_guid(db.link(plane, "section").ok()?);
    let src = m.browser.sources.iter().find(|s| s.source == marker && s.kind == "section-source" && m.section(s.id).is_some())?;
    let s = m.section(src.id)?;
    let depth = (s.end - s.start).unit().perp() * s.depth?;
    let (a, b) = (s.start + depth, s.end + depth);
    let plane = Elevation::from_planes([s.start.0, s.start.1, s.end.0, s.end.1], [a.0, a.1, b.0, b.1], s.crop?).ok()?;
    Some((src.id, src.scale, Some(plane)))
}

fn elevation_mark(
    db: &Records,
    m: &Model,
    source: Id,
    witness: Id,
    view: openarchistudio_core::ids::Guid,
    snap: Snap,
    boxes: &BTreeMap<u64, openarchistudio_core::dims3d::HostGeometry>,
) -> Result<Element> {
    use openarchistudio_core::model::{Spot, SpotProjection};

    let w = db.get(witness);
    require(db.link(w, "dimension")? == source, "ambiguous elevation marker")?;
    let position = db.one(w, "witness-position")?;
    let [station, height] = position.point(87)?;
    // Level dimensions carry a signed elevation at each witness. Even
    // adjacent witnesses are measured from zero, never from one another.
    require((position.mm(151)? - height).abs() < 0.001, "inconsistent spot elevation")?;
    let zero = m.section(view).map_or(0., |s| s.start.dot((s.end - s.start).unit()));
    let mut spot = Spot::new(view, P2(round(station - zero), height));
    if m.adopt_dimension_types {
        spot.type_name = m.adopted_spot_type_name();
    }
    let mut host_span = None;
    if let Snap::Model(g) = snap
        && let Some(id) = m.elements.id(g)
        && (position.mm(79)? - height).abs() < 0.001
        && let Some(h) = boxes.get(&id)
    {
        spot.host = Some(g);
        host_span = Some(h.bounds.map(|p| p[2]));
    }
    spot.projection = Some(Box::new(SpotProjection { source: native_guid(source), reference: snap.source(), host_span }));
    Ok(Element::Spot(spot))
}

impl Project<'_> {
    // A project-map elevation can own drawings even when the user has
    // never saved a view of it. Keep the navigator identity separate from
    // the database and from the marker on the floor plan.
    pub(super) fn elevation_key(&self, owner: Id) -> Result<Id> {
        let rec = self.db.one(self.db.get(owner), "elevation-source")?;
        self.db.link(rec, "elevation-item")
    }
    fn project_elevation(
        &mut self,
        owner: Id,
        saved: Option<(Id, &SourceView)>,
    ) -> Result<(openarchistudio_core::ids::Guid, f64, Elevation)> {
        let db = self.db;
        let v = db.get(owner);
        let id = match saved {
            Some((id, _)) => id,
            None => self.elevation_key(owner)?,
        };
        let plane = db.one(v, "interior-plane")?;
        let marker = db.link(plane, "elevation")?;
        let name = v.text(63)?;
        let code = v.text(69 + 2 * name.encode_utf16().count())?;
        let lines = sections::Lines::read(plane)?;
        let &[[x, y, a, z]] = lines.main.as_slice() else { return Err("unsupported elevation contour".into()) };
        let [p, q, c, d] = lines.far;
        let [lo, hi] = lines.crop;
        let mut elevation = Elevation::from_planes([x, y, a, z], [p, q, c, d], [lo, hi])?;
        let members: std::collections::BTreeSet<_> =
            db.many(v, "document-element").into_iter().filter_map(|id| linked_model(db, db.get(id))).collect();
        require(!members.is_empty(), "no elevation elements")?;
        let m = &self.session.model;
        let walls = members.iter().filter_map(|&g| {
            use openarchistudio_core::walls::{faces, heights};
            let Element::Wall(w) = m.elements.get(g)? else { return None };
            if w.axis_only() || w.arc != 0. || w.slant != 0. || !w.plan_profile.is_empty() {
                return None;
            }
            let normal = (w.end - w.start).unit().perp();
            let (outer, inner) = faces(m, w);
            let corners = [w.start + normal * outer, w.end + normal * outer, w.end + normal * inner, w.start + normal * inner];
            Some((corners, heights(m, w)))
        });
        if elevation.recover_depth(walls) {
            self.report.partial(id, "elevation depth extended to include projected wall faces");
        }
        let [rx, ry, _] = elevation.right;
        let (left, right) = (x * rx + y * ry, a * rx + z * ry);
        let default = SourceView {
            id: native_guid(id),
            source: native_guid(marker),
            folder: String::new(),
            name,
            code,
            kind: "elevation".into(),
            scale: 100.,
            zoom: Some([P2(left.min(right), lo), P2(left.max(right), hi)]),
            layers: String::new(),
            pens: String::new(),
            model_options: String::new(),
            model_options_id: None,
            overrides: String::new(),
            dimensions: String::new(),
            renovation: String::new(),
            placements: Vec::new(),
        };
        let src = saved.map_or(&default, |(_, src)| src);
        self.projected_view(id, src, [elevation.right, [0., 0., 1.]], Some(members), Some(elevation.clip))?;
        if saved.is_none() {
            self.report.partial(marker, "live elevation with fitted frame and default scale");
        }
        Ok((src.id, src.scale, elevation))
    }
    pub(super) fn dimension_sources(&mut self) -> Result<BTreeMap<Id, DimensionSource>> {
        let db = self.db;
        // A chain is owned by a document, including when several views of it
        // have different scale, zoom and layers. Store its geometry once.
        let mut owners = BTreeMap::new();
        let m = &self.session.model;
        for &base in db.ids("document-3d").iter().chain(db.ids("interior-source")).chain(db.ids("worksheet")) {
            if let Ok(key) = projection_owner(db, db.get(base))
                && let Some(src) = m
                    .browser
                    .sources
                    .iter()
                    .find(|v| v.source == native_guid(base) && matches!(m.elements.get(v.id), Some(Element::View3D(_))))
            {
                let plane = db.one(db.get(base), "interior-plane").ok().and_then(|b| Elevation::read(b).ok());
                owners.insert(key, (src.id, src.scale, plane));
            }
        }
        for &key in db.ids("elevation-db") {
            match self.project_elevation(key, None) {
                Ok((id, scale, plane)) => {
                    owners.insert(key, (id, scale, Some(plane)));
                }
                Err(e) => self.report.skip("elevation database", key, &e),
            }
        }
        for (&owner, &(view, scale, _)) in &owners {
            self.annotations_on(owner, native_guid(view.as_u128()).as_u128(), scale)?;
        }
        let m = &self.session.model;
        // The native section already owns its geometry. Only dimensions
        // have been converted to the section's local station system here.
        for &key in db.ids("section-db") {
            if let Some(owner) = section_dimensions(db, m, key) {
                owners.insert(key, owner);
            }
        }
        for (&db_id, floor) in &self.databases {
            if let Some(level) = m.view_named(&self.levels[floor].name) {
                owners.insert(db_id, (m.guid(level), 1., None));
            }
        }
        self.project_grids(owners.iter().filter_map(|(&key, &(view, _, elevation))| {
            let [x, y, _] = elevation?.right;
            (db.is(key, "elevation-db") || db.is(key, "section-db")).then_some((key, view, P2(x, y)))
        }))?;
        Ok(owners)
    }

    pub(super) fn document_dimensions(&mut self, owners: BTreeMap<Id, DimensionSource>) -> Result<()> {
        use openarchistudio_core::model::{DimKind, Dimension3D, DimensionChain3D, Ref3};
        let db = self.db;
        let type_name = self.session.model.dimension_type_for_new(DimKind::Aligned);
        let base_snaps: BTreeMap<_, _> = db.ids("witness").iter().map(|&w| (w, snap(db, w))).collect();
        let m = &self.session.model;
        let mut hosts: std::collections::BTreeSet<_> = base_snaps
            .values()
            .filter_map(|s| match *s {
                Snap::Model(g) => m.elements.id(g),
                _ => None,
            })
            .collect();
        // Give an unsketched slab stable edge identities only when a
        // witness refers to it. Never straighten an existing curved sketch.
        let m = self.session.model_mut();
        for &id in &hosts {
            if let Some(Element::Floor(f)) = m.elements.get_mut(id)
                && f.sketch.is_empty()
            {
                let lines = openarchistudio_core::sketch::lines_of(&f.boundary, &f.openings);
                if openarchistudio_core::sketch::draws(&lines, &f.boundary, &f.openings) {
                    f.sketch = lines;
                }
            }
        }
        super::sync_attributes(m);
        let m = &self.session.model;
        // In an interior elevation the marker and its offset line can both
        // be in front of the furniture. The linked, visible model parts in
        // the elevation database define the occupied depth beyond them.
        // Gather their bounds once, together with the dimension witnesses.
        let mut interiors = Vec::new();
        for src in m.browser.sources.iter().filter(|s| s.kind == "interior-source") {
            if let Some(Element::View3D(v)) = m.elements.get(src.id)
                && let Some(doc) = &v.document
                && let (Some(members), Some([right, _])) = (&doc.members, doc.axes)
            {
                let ids: Vec<_> = members.iter().filter_map(|&g| m.elements.id(g)).collect();
                hosts.extend(ids.iter().copied());
                interiors.push((src.id, right, ids));
            }
        }
        let boxes = openarchistudio_core::view3d::witness_geometry(m, &hosts);
        for (view, right, members) in interiors {
            self.progress.check()?;
            if let Some(Element::View3D(v)) = self.session.model_mut().elements.get_mut(view)
                && let Some(clip) = &mut v.section_box
            {
                // Grow only away from the viewer. Keep the two lateral
                // planes, the near plane and the original height limits.
                for [lo, hi] in members.iter().filter_map(|id| boxes.get(id).map(|h| &h.bounds)) {
                    if hi[2] < clip.min[2] || lo[2] > clip.max[2] {
                        continue;
                    }
                    for (axis, sign) in [-right[1], right[0]].into_iter().enumerate() {
                        if sign > 1e-6 {
                            clip.max[axis] = clip.max[axis].max(hi[axis] + 0.05);
                        } else if sign < -1e-6 {
                            clip.min[axis] = clip.min[axis].min(lo[axis] - 0.05);
                        }
                    }
                }
            }
        }
        let mut slabs = HashMap::new();
        let slab_ids: HashMap<_, _> = db.ids("floor").iter().map(|&id| (native_guid(id), id)).collect();
        let wide = earlier::Layout::read(db) == Some(earlier::Layout::Wide);
        for &id in db.ids("dimension") {
            self.progress.check()?;
            let record = db.get(id);
            let Ok(key) = projection_owner(db, record).or_else(|_| db.link(record, "section-db")).or_else(|_| db.link(record, "database"))
            else {
                self.report.skip("dimension", id, "missing source database");
                continue;
            };
            let Some(&(view, _, plane)) = owners.get(&key) else {
                self.report.skip("3D dimension", id, "missing 3D document");
                continue;
            };
            let witnesses = db.many(record, "witness");
            let (record, settings) = match dimension_fields(record, wide) {
                Ok(fields) => fields,
                Err(e) => {
                    self.report.skip("dimension", id, &e);
                    continue;
                }
            };
            if !witnesses.is_empty() && plane.is_some() && record.byte(157) == Ok(3) && record.byte(214) == Ok(7) {
                for w in witnesses {
                    let snap = base_snaps[&w];
                    match elevation_mark(db, &self.session.model, id, w, view, snap, &boxes) {
                        Ok(mark) => {
                            if matches!(&mark, Element::Spot(sp) if sp.host.is_none()) && !matches!(snap, Snap::Fixed) {
                                self.report.partial(w, "elevation mark retained without a verified host");
                            }
                            if let Err(e) = self.add_paper_element(w, mark) {
                                self.report.skip("spot elevation", w, &e);
                            }
                        }
                        Err(e) => self.report.skip("spot elevation", w, &e),
                    }
                }
                self.report.partial(id, "spot elevations with native markers and partial subelement constraints");
                continue;
            }
            if witnesses.len() < 2 {
                self.report.skip("3D dimension", id, "missing witnesses");
                continue;
            }
            let mut snaps = BTreeMap::new();
            let mut vertices = BTreeMap::new();
            let spatial = db.is(key, "document-db");
            for &w in &witnesses {
                let mut reference = base_snaps[&w];
                if (spatial || plane.is_some() && db.get(w).0.len() == 349)
                    && let Snap::Model(g) = reference
                    && let Some(&slab) = slab_ids.get(&g)
                    && let Some(index) = vertex_key(db.get(w))
                    && let Some(points) = slabs.entry(slab).or_insert_with(|| slab_vertices(db.get(slab)))
                {
                    if let Some(&point) = points.get(&index) {
                        vertices.insert(w, point);
                    } else if spatial {
                        // Vertex IDs are unsigned 32-bit fields in the source.
                        reference = Snap::Lost(missing_vertex(db, native_guid(w), g, index as u32));
                    }
                }
                snaps.insert(w, reference);
            }
            let chain_axis = std::cell::OnceCell::new();
            // The archive may still contain deleted intermediate snaps.
            // Retain their segments for inspection. The next surviving
            // witness measures from the previous surviving one.
            let mut start = 0;
            for (i, pair) in witnesses.windows(2).enumerate() {
                let [first, last] = [pair[0], pair[1]];
                if !matches!(snaps.get(&first), Some(Snap::Lost(_))) {
                    start = i;
                }
                let number = read_number(db, record, settings, last, self.session.model_mut()).unwrap_or_else(|e| {
                    self.report.partial(last, &e);
                    Number { name: type_name.clone(), ..Number::default() }
                });
                let segment = || -> Result<Dimension3D> {
                    let mut detached = pair.iter().any(|key| matches!(snaps.get(key), Some(Snap::Lost(_))));
                    let a = db.one(db.get(first), "witness-position")?;
                    let b = db.one(db.get(last), "witness-position")?;
                    let pt = |v: Data, origin| -> Result<[f64; 3]> {
                        match plane {
                            Some(p) => Ok(p.project_back(v.point(if origin { 71 } else { 87 })?)),
                            None if db.is(key, "worksheet-db") || db.is(key, "database") => {
                                let [x, y] = v.point(if origin { 71 } else { 87 })?;
                                Ok([x, y, 0.])
                            }
                            None => v.point(if origin { 103 } else { 127 }),
                        }
                    };
                    let mut ends = [pt(a, false)?, pt(b, false)?];
                    // An independent point in a 3D document carries its own
                    // model coordinates. The position block can still name
                    // the first point of the old chain after hosts were deleted.
                    let fixed = |w: Id| -> Option<[f64; 3]> {
                        let data = db.get(w);
                        if !db.is(key, "document-db") || !matches!(snaps.get(&w), Some(Snap::Fixed)) {
                            return None;
                        }
                        let point = witness_fields(data).ok()?.point(124).ok()?;
                        let pos = pt(db.one(data, "witness-position").ok()?, false).ok()?;
                        let axis = unit(sub(pt(b, false).ok()?, pt(a, false).ok()?));
                        (dot(sub(point, pos), axis).abs() < 0.001).then_some(point)
                    };
                    let origin = |w, v| fixed(w).map_or_else(|| pt(v, true), Ok);
                    let mut origins = [origin(first, a)?, origin(last, b)?];
                    let mut expected = b.mm(151)?;
                    let mut first = first;
                    let mut retained_measure = None;
                    // Accept a continuous, collinear run only. A missing
                    // terminal point never extrapolates the chain.
                    let attached = |w: Id| match snaps.get(&w) {
                        Some(Snap::Model(g)) => self.session.model.elements.id(*g).is_some_and(|id| boxes.contains_key(&id)),
                        Some(Snap::Fixed) => fixed(w).is_some(),
                        _ => false,
                    };
                    if i > start && attached(witnesses[start]) && attached(last) {
                        let linked = || -> Result<_> {
                            let old = db.one(db.get(witnesses[start]), "witness-position")?;
                            let p = pt(old, false)?;
                            let mut total = expected;
                            for &w in &witnesses[start + 1..=i] {
                                total += db.one(db.get(w), "witness-position")?.mm(151)?;
                            }
                            let diff = openarchistudio_core::view3d::sub(ends[1], p);
                            let length = openarchistudio_core::view3d::dot(diff, diff).sqrt();
                            require(length > 0.001 && (length - total).abs() < 0.001, "discontinuous dimension gap")?;
                            Ok((p, origin(witnesses[start], old)?, length))
                        };
                        if let Ok((p, origin, length)) = linked() {
                            // The last witness retains the original readout, even
                            // when a missing neighbour lengthens the visible line.
                            // Its manual offset already refers to the visible span.
                            if number.value.is_none() && expected > 0.001 {
                                retained_measure = Some(expected);
                            }
                            ends[0] = p;
                            origins[0] = origin;
                            expected = length;
                            first = witnesses[start];
                            detached = false;
                        }
                    }
                    let m = &self.session.model;
                    let hosts = std::array::from_fn(|i| {
                        let Snap::Model(g) = *snaps.get(&[first, last][i])? else { return None };
                        let mut point = origins[i];
                        let mut projected = None;
                        if let Some(&corner) = vertices.get(&[first, last][i]) {
                            projected = plane.and_then(|p| p.corner_axis(corner, point));
                            if spatial || projected.is_some() {
                                point = [corner.0, corner.1, point[2]];
                            }
                        }
                        let host = boxes.get(&m.elements.id(g)?)?;
                        let mut anchor = host.anchor(m, g, point);
                        if let Some(p) = plane
                            && let Some(Element::Floor(f)) = m.elements.get(g)
                            && dimensions::line_pick(db.get([first, last][i])) == Some(-4)
                            && let Some(pick) = host.slab_midpoint(f, P2(p.right[0], p.right[1]), point)
                        {
                            anchor.attachment = Some(pick);
                        }
                        if anchor.attachment.is_none() && db.is(key, "database") {
                            let wall = match m.elements.get(g) {
                                Some(Element::Door(o) | Element::Window(o)) => o.host,
                                _ => g,
                            };
                            let reversed = self.walls.get(&native_guid(wall.as_u128()).as_u128()).map(|w| w.reversed);
                            anchor.attachment = dimensions::plan_point(m, g, db.get([first, last][i]), point, reversed);
                        }
                        if let Some(openarchistudio_core::model::WitnessAttachment::Boundary { vertex, projection, .. }) =
                            &mut anchor.attachment
                        {
                            // Keep the real corner as the baseline for a projection.
                            // A spatial witness instead carries its own model point.
                            *projection = projected;
                            if projection.is_none() {
                                *vertex = P2(origins[i][0], origins[i][1]);
                            }
                        }
                        if anchor.attachment.is_none()
                            && matches!(m.elements.get(g), Some(Element::DetailLine(_) | Element::FilledRegion(_)))
                        {
                            return None;
                        }
                        Some(anchor)
                    });
                    // Distinct snaps can lie at the same station. Retain the axis
                    // of their chain so moving one host can separate them again.
                    use openarchistudio_core::view3d::{dot, sub, unit};
                    let delta = sub(ends[1], ends[0]);
                    let axis = if dot(delta, delta) <= 1e-10 {
                        *chain_axis.get_or_init(|| {
                            witnesses
                                .iter()
                                .filter_map(|&id| pt(db.one(db.get(id), "witness-position").ok()?, false).ok())
                                .map(|at| sub(at, ends[0]))
                                .find(|&v| dot(v, v) > 1e-10)
                                .map(unit)
                        })
                    } else {
                        None
                    };
                    if plane.is_some() || db.is(key, "database") || db.is(key, "worksheet-db") {
                        let along = axis.unwrap_or_else(|| unit(delta));
                        for (i, w) in [first, last].into_iter().enumerate() {
                            if matches!(snaps.get(&w), Some(Snap::Fixed)) {
                                origins[i] = fixed_drawing_origin(witness_fields(db.get(w))?, ends[i], along, origins[i], plane);
                            }
                        }
                    }
                    // A planar drawing has a zero normal. Spatial dimensions
                    // keep the sign, including those on an inverted plane.
                    let normal = [settings.number(0)?, settings.number(8)?, settings.number(16)?];
                    let plane_normal = ((dot(normal, normal) - 1.).abs() < 1e-5).then(|| unit(normal));
                    let d = Dimension3D {
                        view,
                        at: ends[0],
                        type_name: number.name,
                        refs: ends.map(|at| Ref3 { at, edge: None }),
                        chain: Some(Box::new(DimensionChain3D {
                            axis,
                            plane_normal,
                            source: native_guid(id),
                            witnesses: [native_guid(first), native_guid(last)],
                            origins,
                            anchors: hosts,
                            witness_sources: [first, last].map(|w| snaps.get(&w).copied().and_then(Snap::source)),
                            detached,
                            value: number.value,
                            retained_measure,
                            full_span: false,
                            label: number.label,
                            lettering: None,
                        })),
                    };
                    let len = openarchistudio_core::dims3d::length(&d);
                    require(len > 1e-5 || axis.is_some(), "coincident 3D witnesses")?;
                    require((len - expected).abs() < 0.001, "inconsistent 3D dimension value")?;
                    Ok(d)
                };
                let built = segment();
                if let Ok(d) = &built
                    && let Some(c) = d.chain.as_deref()
                {
                    if c.detached {
                        self.report.partial(last, "missing model reference, segment retained but hidden");
                    } else if c.witnesses[0] != native_guid(first) {
                        self.report
                            .partial(last, "dimension continued between surviving witnesses, check original label against measured length");
                    }
                }
                if let Err(e) = built.and_then(|d| self.add_paper_element(last, Element::Dimension3D(d))) {
                    self.report.skip("3D dimension segment", last, &e);
                } else if let Some(pen) =
                    number.pen.or_else(|| record.short(162).ok().and_then(|n| u8::try_from(n).ok()).filter(|&n| n > 0))
                {
                    self.session.model_mut().pen_sets.numbers.insert(native_guid(last), pen);
                }
            }
            self.report.partial(
                id,
                if db.is(key, "database") {
                    "plan dimension chain, subelement constraints incomplete"
                } else {
                    "3D dimension chain, subelement constraints incomplete"
                },
            );
        }
        Ok(())
    }

    pub(super) fn earlier_zones(&mut self) -> Result<()> {
        rooms::Zones::import(self).map(|_| ())
    }

    pub(super) fn saved_views(&mut self) -> Result<()> {
        let db = self.db;
        let zones = rooms::Zones::import(self)?;
        let schemes = schedules::schemes(db);
        let mut seen = HashSet::new();
        let mut folders = Vec::new();
        let mut sources = Vec::new();
        let mut labels = HashMap::<_, HashSet<String>>::new();
        let groups = navigator::groups(db, self.progress, &mut self.report)?;
        for group in groups.into_iter().map(Some).chain([None]) {
            let (key, folder, ids) = match group {
                Some(g) => (Some((g.id, g.owner)), g.name, g.views),
                None => (None, String::new(), navigator::views(db).collect()),
            };
            let mut rows = Vec::new();
            for id in ids {
                if !seen.insert(id) {
                    continue;
                }
                self.progress.check()?;
                let (mut data, level, base) = match read(db, id, &folder) {
                    Ok(pair) => pair,
                    Err(e) => {
                        self.report.skip("saved view", id, &e);
                        continue;
                    }
                };
                if let Some(key) = data.model_options_id {
                    match self.session.model.model_options.sets.get(&key) {
                        None => {
                            data.model_options_id = None;
                            self.report.partial(id, "missing model options combination");
                        }
                        Some(set) if data.model_options.is_empty() => data.model_options.clone_from(&set.name),
                        Some(_) => {}
                    }
                }
                if let Some(level) = level {
                    if data.name.trim().is_empty()
                        && let Some(storey) = self.levels.get(&level)
                    {
                        data.name.clone_from(&storey.name);
                    }
                    match self.plan_view(id, &data, level) {
                        Ok(()) => {
                            rows.push(Item::View(data.id));
                            self.report.partial(id, "saved plan without complete overrides");
                        }
                        Err(e) => self.report.skip("plan view", id, &e),
                    }
                } else if data.kind == "sheet-index" {
                    if let Ok(tag @ (b"ELED" | b"RUSD" | b"MOCD")) = db.get(base).bytes(72, 4) {
                        let result = db
                            .get(base)
                            .id(56)
                            .and_then(|key| schemes.get(&key).copied().ok_or_else(|| "missing schedule scheme".into()))
                            .and_then(|scheme| {
                                if tag == b"RUSD" {
                                    self.finish_schedule(id, &data, scheme)
                                } else if tag == b"MOCD" {
                                    self.material_schedule(id, &data, scheme)
                                } else if let Ok(criteria) = rooms::criteria(scheme, 1.) {
                                    self.length_schedule(id, &data, scheme, criteria, "wall")
                                } else if let Ok(criteria) = rooms::criteria(scheme, 4.) {
                                    self.length_schedule(id, &data, scheme, criteria, "window")
                                } else {
                                    zones.schedule(self, id, &data, scheme)
                                }
                            });
                        if let Err(e) = result {
                            self.report.skip("saved schedule", id, &e);
                        }
                    } else if let Err(e) = self.sheet_index(id, base, &data) {
                        self.report.skip("sheet index", id, &e);
                    }
                } else if data.kind == "worksheet" {
                    let result = db
                        .one(db.get(base), "worksheet-db")
                        .and_then(|_| self.projected_view(id, &data, [[1., 0., 0.], [0., 1., 0.]], Some(Default::default()), None));
                    match result {
                        Ok(()) => {
                            rows.push(Item::View(data.id));
                            self.report.partial(id, "vector worksheet with partial decoration");
                        }
                        Err(e) => self.report.skip("worksheet", id, &e),
                    }
                } else if data.kind == "section-source" {
                    match self.section_view(id, &data, base) {
                        Ok(()) => {
                            rows.push(Item::View(data.id));
                            if let Some(steps) = self.section_steps.get(&data.id) {
                                rows.extend(steps.iter().copied().map(Item::View));
                                self.report.partial(id, "stepped section split into parallel native sections with partial annotations");
                            } else {
                                self.report.partial(id, "saved section with partial graphics and annotations");
                            }
                        }
                        Err(e) => self.report.skip("saved section", id, &e),
                    }
                } else if data.kind == "elevation-source" {
                    let result = db.link(db.get(base), "elevation-db").and_then(|owner| self.project_elevation(owner, Some((id, &data))));
                    match result {
                        Ok(_) => {
                            rows.push(Item::View(data.id));
                            self.report.partial(id, "saved elevation with partial host geometry and annotations");
                        }
                        Err(e) => self.report.skip("saved elevation", id, &e),
                    }
                } else if data.kind == "interior-source" {
                    match self.interior_view(id, &data, base) {
                        Ok(()) => {
                            rows.push(Item::View(data.id));
                            self.report.partial(id, "interior elevation with partial host geometry and annotations");
                        }
                        Err(e) => self.report.skip("interior elevation", id, &e),
                    }
                } else if matches!(data.kind.as_str(), "axonometry" | "perspective") {
                    match self.projection_view(id, &data) {
                        Ok(()) => {
                            rows.push(Item::View(data.id));
                            if data.kind == "perspective" {
                                self.report.partial(id, "live perspective camera with partial display settings");
                            } else {
                                self.report.partial(id, "live axonometry with fitted frame and partial display settings");
                            }
                        }
                        Err(e) => self.report.skip(&data.kind, id, &e),
                    }
                } else if data.kind == "document-3d" {
                    match self.document_view(id, &data, base) {
                        Ok(()) => {
                            rows.push(Item::View(data.id));
                            self.report.partial(id, "vector 3D document with incomplete model and annotations");
                        }
                        Err(e) => self.report.skip("3D document", id, &e),
                    }
                } else {
                    self.report.partial(id, "saved view settings retained without a live projection");
                }
                // The saved view can have a different sun from its source document.
                // Keep the document's settings if the optional snapshot is absent.
                if let Ok(p) = saved_projection(db, id)
                    && let (Ok(azimuth), Ok(altitude)) = (p.number(51), p.number(59))
                    && let Some(view) = self.session.model_mut().elements.get_mut(data.id)
                    && let Some(g) = openarchistudio_core::graphics::graphics_mut(view)
                {
                    g.sun.azimuth = azimuth.rem_euclid(360.);
                    g.sun.altitude = altitude.clamp(0.1, 90.);
                }
                if let Ok(options) = navigator::options(db, id) {
                    if level.is_some() {
                        apply_floor_cut(db, options, self.session.model_mut(), id, &mut self.report);
                    }
                    let structure = structure_option(db, options).unwrap_or_else(|why| {
                        self.report.partial(id, &why);
                        None
                    });
                    let numbers = dimensions::format(db, options).unwrap_or_else(|why| {
                        self.report.partial(id, &why);
                        None
                    });
                    for &key in std::iter::once(&data.id).chain(self.section_steps.get(&data.id).into_iter().flatten()) {
                        if let Some(g) =
                            self.session.model_mut().elements.get_mut(key).and_then(openarchistudio_core::graphics::graphics_mut)
                        {
                            if let Some(mode) = structure {
                                g.structure = mode;
                            }
                            if let Some(format) = numbers {
                                g.dimension_format = Some(format);
                            }
                        }
                    }
                }
                // Store the initial screen position on the live view only.
                // Keep the source bounds and every placed drawing's independent clip.
                if (level.is_some() || matches!(data.kind.as_str(), "section-source" | "elevation-source"))
                    && let Ok(record) = navigator::options(db, id).and_then(|v| db.one(v, "view-zoom"))
                {
                    let views = std::iter::once(&data.id).chain(self.section_steps.get(&data.id).into_iter().flatten());
                    let m = self.session.model_mut();
                    for &key in views {
                        let Some(e) = m.elements.get_mut(key) else { continue };
                        let (zero, g) = match e {
                            Element::PlanView(p) => (0., &mut p.graphics),
                            Element::Section(s) | Element::Elevation(s) => (s.start.dot((s.end - s.start).unit()), &mut s.graphics),
                            _ => continue,
                        };
                        if let Err(e) = window_from_zoom(record, zero, g) {
                            self.report.partial(id, &format!("initial window unavailable: {e}"));
                        }
                    }
                }
                sources.push(data);
            }
            if let Some((id, owner)) = key {
                let taken = labels.entry(owner).or_default();
                let name = paper::folder_label(&folder, |candidate| taken.contains(candidate));
                let mut group = Folder::new(&name);
                taken.insert(name);
                group.guid = native_guid(id);
                group.items = rows;
                folders.push((id, owner, group));
            }
        }
        let mut nested = HashMap::<_, Vec<Folder>>::new();
        for (id, owner, mut group) in folders.into_iter().rev() {
            group.folders = nested.remove(&Some(id)).unwrap_or_default();
            group.folders.reverse();
            nested.entry(owner).or_default().push(group);
        }
        let mut folders = nested.remove(&None).unwrap_or_default();
        folders.reverse();
        let m = self.session.model_mut();
        // The additional parallel frames share the original section's
        // dimension owners, even after the import session is closed.
        for (&first, steps) in &self.section_steps {
            let Some(source) = sources.iter().find(|s| s.id == first).cloned() else { continue };
            for &id in steps {
                if let Some(s) = m.section(id) {
                    let step = SourceView { id, name: s.name.clone(), placements: Vec::new(), ..source.clone() };
                    sources.push(step);
                }
            }
        }
        for s in &sources {
            if let Some(key) = s.model_options_id
                && let Some(view) = m.elements.get_mut(s.id)
                && let Some(g) = openarchistudio_core::graphics::graphics_mut(view)
            {
                g.model_options_id = Some(key);
            }
        }
        if let Some((story, options)) = layers::plan_window(db) {
            apply_floor_cut(db, options, m, story, &mut self.report);
            if let Some(Element::Level(level)) = m.elements.get_mut(native_guid(story)) {
                match dimensions::format(db, options) {
                    Ok(Some(format)) => level.graphics.dimension_format = Some(format),
                    Err(why) => self.report.partial(story, &why),
                    Ok(None) => {}
                }
                match structure_option(db, options) {
                    Ok(Some(mode)) => level.graphics.structure = mode,
                    Err(why) => self.report.partial(story, &why),
                    Ok(None) => {}
                }
            }
        }
        m.browser.sources = sources;
        if !folders.is_empty() {
            m.browser.mode = openarchistudio_core::browser::Mode::Folders;
        }
        m.browser.views.folders.extend(folders);
        Ok(())
    }

    fn plan_view(&mut self, id: Id, data: &SourceView, floor: i32) -> Result<()> {
        let m = &self.session.model;
        let level = &self.levels.get(&floor).ok_or("missing storey")?.name;
        let level = m.view_named(level).ok_or("missing plan")?;
        let mut name = data.name.clone();
        let mut n = 1;
        while m.view_named(&name).is_some() {
            name = format!("{} · {n}", data.name);
            n += 1;
        }
        let mut plan = PlanView {
            level: m.guid(level),
            name,
            primary: false,
            level_annotations: true,
            ceiling: false,
            view_range: Default::default(),
            crop: None,
            crop_visible: false,
            graphics: Default::default(),
            parent: None,
            section_box: false,
            underlay: None,
            scope_box: None,
        };
        plan.graphics.scale = Some(data.scale);
        self.add_paper_element(id, Element::PlanView(plan))
    }

    fn projection_view(&mut self, id: Id, src: &SourceView) -> Result<()> {
        use openarchistudio_core::view3d::{cross, dot, unit};
        let settings = saved_projection(self.db, id)?;
        let mut v = if src.kind == "perspective" {
            saved_camera(settings)?
        } else {
            require(settings.byte(90)? == 0, "perspective camera in axonometry")?;
            let [r, u] = projection_axes(settings, 158)?;
            let back = cross(r, u);
            require(dot(back, back) > 1e-10, "invalid view direction")?;
            openarchistudio_core::model::View3D {
                azimuth: (-r[0]).atan2(r[1]).to_degrees(),
                elevation: unit(back)[2].clamp(-1., 1.).asin().to_degrees().clamp(-89., 89.),
                ..openarchistudio_core::model::View3D::default_view()
            }
        };
        if let Some(edges) = projection_edges(self.db, settings) {
            v.display.edges = edges;
        }
        v.name = src.name.clone();
        let mut n = 1;
        while self.session.model.view_named(&v.name).is_some() {
            n += 1;
            v.name = format!("{} · {n}", src.name);
        }
        v.graphics.scale = Some(src.scale);
        self.add_paper_element(id, Element::View3D(v))
    }

    fn document_view(&mut self, id: Id, src: &SourceView, base: Id) -> Result<()> {
        let db = self.db;
        let owner = db.one(db.get(base), "document-db")?;
        let settings = db.one(owner, "document-settings")?;
        let (origin, extra, selection) = document_layout(settings)?;
        let members = match selection {
            DocumentSelection::All => None,
            DocumentSelection::Explicit { start, count } => {
                let mut ids = std::collections::BTreeSet::new();
                for i in 0..count {
                    ids.insert(native_guid(settings.id(start + 16 * i)?));
                }
                Some(ids)
            }
            DocumentSelection::Projected => {
                let ids: std::collections::BTreeSet<_> =
                    db.many(owner, "document-element").into_iter().filter_map(|id| linked_model(db, db.get(id))).collect();
                require(!ids.is_empty(), "no linked 3D document elements")?;
                Some(ids)
            }
        };
        let [r, u] = projection_axes(settings, origin)?;
        let azimuth = settings.number(origin - 107)?;
        let altitude = settings.number(origin - 99)?;
        let sun = openarchistudio_core::graphics::Sun {
            azimuth: azimuth.rem_euclid(360.),
            altitude: altitude.clamp(0.1, 90.),
            ..Default::default()
        };
        let lighting = if settings.byte(origin + 146)? != 3 {
            super::lighting::samples(db, owner, &self.session.model, [r, u], sun.direction())
        } else {
            Vec::new()
        };
        self.projected_view(id, src, [r, u], members, None)?;
        if selection == DocumentSelection::Projected {
            self.report.partial(id, "3D document membership restored from projected elements without full filter and clipping settings");
        }
        if let Some(Element::View3D(v)) = self.session.model_mut().elements.get_mut(native_guid(id)) {
            let projection = &mut v.graphics.projection;
            // 2 = illuminated colour, 3 = native surface colour without lighting.
            projection.shaded_fill = settings.byte(origin + 146)? != 3;
            projection.cut_pen = Some(1);
            projection.outline_pen = (settings.byte(origin + 150)? == 1).then_some(settings.byte(origin + 151)?.max(1) as u8);
            projection.hidden_edges = settings.byte(origin + 163 + extra / 2)? == 1;
            projection.hidden_style = self.line_types.get(&settings.short(origin + 167 + extra)?).cloned();
            projection.hidden_pen = settings.byte(origin + 171 + extra)?.max(1) as u8;
            v.graphics.sun = openarchistudio_core::graphics::Sun {
                shadows: settings.byte(origin + 178 + extra)? == 1,
                contours: settings.byte(origin + 179 + extra)? == 1,
                ..sun
            };
            if let Some(doc) = &mut v.document {
                doc.lighting = lighting;
            }
        }
        Ok(())
    }
    fn interior_view(&mut self, id: Id, src: &SourceView, base: Id) -> Result<()> {
        let v = self.db.get(base);
        let db = self.db;
        let elevation = Elevation::read(db.one(v, "interior-plane")?)?;
        let owner = db.one(v, "interior-db")?;
        let members: std::collections::BTreeSet<_> =
            db.many(owner, "document-element").into_iter().filter_map(|id| linked_model(db, db.get(id))).collect();
        require(!members.is_empty(), "no elevation elements")?;
        self.projected_view(id, src, [elevation.right, [0., 0., 1.]], Some(members), Some(elevation.clip))
    }

    fn projected_view(
        &mut self,
        id: Id,
        src: &SourceView,
        axes: [[f64; 3]; 2],
        members: Option<std::collections::BTreeSet<openarchistudio_core::ids::Guid>>,
        clip: Option<openarchistudio_core::model::SectionBox>,
    ) -> Result<()> {
        use openarchistudio_core::model::{ParallelFrame, View3D};
        use openarchistudio_core::view3d::{
            cross,
            document::{Document, centre},
            dot, unit,
        };
        let [r, u] = axes;

        let back = unit(cross(r, u));
        let bounds = src.zoom.ok_or("no saved bounds for 3D document")?;
        let doc = Document {
            source: src.source,
            reference: src.code.clone(),
            members,
            axes: Some(axes),
            bounds,
            paper_offsets: Default::default(),
            lighting: Vec::new(),
        };
        doc.check()?;
        let mut v = View3D::default_view();
        v.section_box = clip;
        // Interior elevations use the paint colour directly. A 3D document's
        // own surface mode is restored from its projection record below.
        v.graphics.projection.shaded_fill = src.kind != "interior-source";
        v.name = if src.kind == "worksheet" || clip.is_some() { format!("{} {}", src.code, src.name) } else { src.name.clone() };
        let mut n = 1;
        while self.session.model.view_named(&v.name).is_some() {
            v.name = format!("{} · {n}", src.name);
            n += 1;
        }
        v.azimuth = (-r[0]).atan2(r[1]).to_degrees();
        v.elevation = back[2].clamp(-1., 1.).asin().to_degrees().clamp(-89., 89.);
        v.parallel_frame = Some(ParallelFrame {
            target: centre(axes, (bounds[0] + bounds[1]) * 0.5),
            height: (bounds[1] - bounds[0]).1 / dot(u, u).sqrt(),
        });
        v.document = Some(Box::new(doc));
        v.graphics.scale = Some(src.scale);
        v.graphics.style = openarchistudio_core::graphics::VisualStyle::Shaded;
        self.add_paper_element(id, Element::View3D(v))
    }

    pub(super) fn linked_drawing(&mut self, sheet: Id, key: Id) -> Result<bool> {
        let db = self.db;
        let id = db.link(db.get(key), "drawing")?;
        let v = db.get(id);
        let Ok(link) = db.one(v, "linked-drawing") else { return Ok(false) };
        let reference = db.one(link, "drawing-source")?;
        let source = native_guid(reference.id(if matches!(reference.byte(44)?, 2 | 4) { 46 } else { 50 })?);
        let m = self.session.model_mut();
        let Some(info) = m.browser.sources.iter_mut().find(|r| r.id == source) else { return Ok(false) };
        let at = drawing_origin(v);
        let frame = pair(v, at + 25)?;
        let [x, y] = v.point(at)?;
        let origin = P2(x, y);
        let position = DrawingPosition::read(v)?;
        let angle = position.angle()?;
        let scale = position.scale()?;
        let sheet = native_guid(sheet);
        let source_scale = info.scale;
        info.placements.push(SourcePlacement { id: native_guid(id), sheet, origin, frame, scale, angle });
        require(
            m.plan_view(source).is_some()
                || matches!(m.elements.get(source), Some(Element::Schedule(_) | Element::Section(_)))
                || matches!(m.elements.get(source),Some(Element::View3D(v)) if v.document.is_some()),
            "missing live projection",
        )?;
        let polygon = drawing_outline(v, frame, m.plan_view(source).is_some())?;
        require(angle == 0., "rotated plan frame")?;
        let frame = match m.elements.get(source) {
            Some(Element::Schedule(sc)) if scale == 1. && polygon.is_empty() => {
                sc.sheet_index.as_ref().map_or(frame, |index| {
                    // A live list can start inside a larger paper frame. Its
                    // saved origin, not the blank margin, locates the table.
                    if sc.of != "sheet"
                        && origin.0 >= frame[0].0
                        && origin.1 <= frame[1].1
                        && origin.1 > frame[0].1
                        && origin.0 + index.widths.iter().sum::<f64>() <= frame[1].0 + 1e-6
                    {
                        [P2(origin.0, frame[0].1), P2(frame[1].0, origin.1)]
                    } else {
                        index_frame(frame, origin, &index.widths)
                    }
                })
            }
            _ => frame,
        };
        let at = (frame[0] + frame[1]) * 0.5;
        let crop = frame.map(|p| (p - origin) * scale);
        let title_layout = match titles::read(db, id, &position, frame, scale) {
            Ok(title) => title.map(Box::new),
            Err(e) => {
                self.report.partial(id, &format!("drawing title: {e}"));
                None
            }
        };
        let follow_scale = title_layout.is_some() && (source_scale - scale).abs() < 1e-6 && (position.magnification()? - 1.).abs() < 1e-8;
        let vp = Viewport {
            manual_update: false,
            external_only: true,
            drawing: None,
            polygon,
            sheet,
            view: source,
            at,
            scale,
            angle,
            follow_scale,
            detail_number: None,
            crop: Some(crop),
            transparent: true,
            hide_title: title_layout.is_none(),
            title_layout,
            border: v.int(181)? != 0,
            anchor: 4,
        };
        if matches!(m.elements.get(source), Some(Element::Section(_))) {
            self.section_drawing(id, vp, origin)?;
        } else {
            self.add_paper_element(id, Element::Viewport(vp))?;
        }
        self.report.partial(id, "linked drawing with approximate view graphics");
        Ok(true)
    }
}
