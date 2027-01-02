//! Additional polygon commands. Work in the original coordinates so a
//! non-uniform scale or a reflection applies to the complete curve.
use super::frame::{product, scale};
use super::*;

type Point = [f64; 2];
/// Coordinates or a direction as formulas.
type Place = [String; 2];

/// A POLY2_ status can also change the geometry or close a ring. Only a
/// proven bit can be left to the visibility formula of the outgoing edge.
pub(super) fn visibility_bit(b: &Builder, status: &str) -> bool {
    if number(status).is_ok() {
        return false;
    }
    let bit = algebra::is_test(status)
        || cells::whole(b, status).is_some_and(|values| values.iter().all(|&x| matches!(x, 0 | 1)))
        || b.data["parameters"].as_array().into_iter().flatten().any(|p| p["name"] == status && p["kind"] == "yesno");
    bit && cases::settled(&b.shared, &b.guard, status).is_none()
}

#[derive(PartialEq)]
enum Stroke {
    Draw,
    Gap,
    When(String),
}

/// Store changes at corners so all chords of a curve share the same stroke.
#[derive(Default)]
pub(super) struct Edges(Vec<(usize, Stroke)>);

impl Edges {
    pub(super) fn start(&mut self, edge: usize, draw: bool, test: Option<&str>) {
        let next = match test {
            Some(test) => Stroke::When(test.to_owned()),
            None if draw => Stroke::Draw,
            None => Stroke::Gap,
        };
        if self.0.last().map_or(&Stroke::Draw, |(_, stroke)| stroke) != &next {
            self.0.push((edge, next));
        }
    }

    pub(super) fn draw(&self, b: &mut Builder, points: &[Place], closed: bool) -> Result<()> {
        // A stroke has round caps and its own dash phase. Share the endpoint
        // of adjacent runs when a full line must be split.
        const STROKE_POINTS: usize = 64;
        let last = points.len() - if closed { 1 } else { 2 };
        let (mut start, mut stroke) = (0, &Stroke::Draw);
        for (end, next) in self.0.iter().map(|(i, s)| ((*i).min(last), s)).chain(std::iter::once((last, &Stroke::Gap))) {
            let draw = |b: &mut Builder| {
                (start..end).step_by(STROKE_POINTS - 1).try_for_each(|i| {
                    let line = &points[i..=end.min(i + STROKE_POINTS - 1)];
                    b.push("symbols", json!({"line":line}))
                })
            };
            match stroke {
                Stroke::Draw => draw(b)?,
                Stroke::When(test) if start < end => {
                    let guard = flow::guard(&b.shared, &b.guard, test)?;
                    let outer = std::mem::replace(&mut b.guard, guard);
                    let result = draw(b);
                    b.guard = outer;
                    result?;
                }
                _ => {}
            }
            (start, stroke) = (end, next);
        }
        Ok(())
    }
}

#[test]
fn plan_edge_visibility_keeps_the_fill_the_other_strokes_and_the_outer_guard() {
    let (catalog, loaded, mut issues) = (Catalog::default(), Loaded::default(), Vec::new());
    let mut context = Context::new(&catalog, &loaded, &mut issues);
    let entry = Entry { path: "Trim.gsm".into(), ..Entry::default() };
    let mut b = Builder::new();
    b.input("Inside", "yesno", json!(false)).unwrap();
    b.input("Detail", "yesno", json!(true)).unwrap();
    b.vars.insert("inside".into(), "Inside".into());
    b.guard = Some("Detail".into());
    let mut scripts = source::Scripts::default();
    scripts
        .by_role
        .insert("2DSC".into(), "fill 65\npoly2_b 5,3, 5,5, 0,0,1, 2,0,0+1*not(inside), 2,1,0, 0,1,1, 0,0,-1\nline2 4,0,4,1".into());
    context.run(&mut b, &entry, &scripts, "2DSC", Frame::default()).unwrap();
    let marks = b.data["symbols"].as_array().unwrap();
    assert_eq!(marks.len(), 5, "{marks:?}");
    assert_eq!(marks[0]["fill"]["rings"][0].as_array().unwrap().len(), 4);
    for i in [0, 1, 3, 4] {
        assert_eq!(marks[i]["visible"], "Detail");
    }
    let edge = &marks[2];
    assert_eq!(edge["line"][0], marks[1]["line"][1]);
    assert_eq!(edge["line"][1], marks[0]["fill"]["rings"][0][2]);
    assert_eq!(edge["visible"], "and(Detail,not(Inside))");
    assert!(b.needs.borrow().is_empty());
}

#[test]
fn plan_edge_visibility_never_confuses_closure_or_an_arc_with_a_bit() {
    let b = Builder::new();
    assert!(visibility_bit(&b, "if(Choice,0,1)"));
    for status in ["if(Choice,-1,1)", "if(Choice,1,901)", "if(Choice,0,0.5)", "Index"] {
        assert!(!visibility_bit(&b, status), "{status}");
    }
}

#[derive(Default)]
pub(super) struct Path {
    first: Option<Point>,
    current: Option<Point>,
    tangent: Option<Point>,
    pub(super) centre: Option<Point>,
    /// The centre, where the last edge ends and which way it goes there, as
    /// formulas. The way only where `tangent` can't tell.
    pub(super) pivot: Option<Place>,
    place: Option<Place>,
    /// Centre and first point of adjacent radial arcs (3000).
    circle: Option<(Place, Place)>,
    /// Where it began, as formulas.
    began: Option<Place>,
    heading: Option<Place>,
    after_arc: bool,
    followed: bool,
    pub(super) turns: std::collections::BTreeMap<usize, Value>,
    /// How far one chord turns where arcs become chords.
    chord: Option<f64>,
}

#[test]
fn plan_text_curved_frame_keeps_dynamic_arc_ends_within_the_formula_limit() {
    let mut b = Builder::new();
    b.shared.on = true;
    let mut frame = Frame::default();
    frame.plan_transform("rot2", &["Bearing".into()]).unwrap();
    // Two variable radii are mixed twice, first by the arc then by the plan axes.
    let radius = format!("({})", ["Width/8"; 26].join("+"));
    let mut path = Path { pivot: Some(["0".into(), "0".into()]), place: Some([radius.clone(), radius]), ..Default::default() };
    let mut profile = vec![["0".into(), "0".into()]];
    path.follow(45., &mut b, &frame, &mut profile, Some(1.)).unwrap();
    assert!(profile[1].iter().all(|v| v.len() <= 900 && v.contains("Bearing")));
    assert!(b.shared.list.borrow().iter().any(|(_, v)| v.contains("Width")));
}

#[test]
fn symmetric_arc_closes_on_its_moving_start_but_a_different_radius_still_projects() {
    let mut b = Builder::new();
    b.shared.on = true;
    let centre: Place = ["Axis".into(), "Level".into()];
    let left = b.shared.named("(Axis)-(Span)".into(), 0).unwrap();
    let start: Place = [left, "(Level)+(Rise)".into()];
    let first: Place = ["(Axis)+(Span)".into(), "(Level)+(Rise)".into()];
    let arc = |b: &mut Builder, ray: &Place| {
        let mut path = Path { pivot: Some(centre.clone()), place: Some(start.clone()), began: Some(first.clone()), ..Default::default() };
        let mut profile = vec![first.clone(), start.clone()];
        path.curve(3000, ray, b, &Frame::default(), &mut profile, Some(1.)).unwrap();
        path
    };
    let path = arc(&mut b, &first);
    assert_eq!(path.place.as_ref(), Some(&first));
    assert_eq!(path.returned(&b), Some(true));
    assert!(!path.unsettled(&b));
    assert!(path.turns.contains_key(&1));

    // Sharing just the height does not put the given point on the circle.
    let other: Place = ["(Axis)+(Other)".into(), first[1].clone()];
    let path = arc(&mut b, &other);
    assert_ne!(path.place.as_ref(), Some(&other));
    assert_ne!(path.returned(&b), Some(true));

    // Both angles may vary. A named coordinate, reflection or a fixed
    // angle on one end must not introduce a tiny closing edge.
    let x = b.shared.named("(Radius)*(sin(Bearing))".into(), 0).unwrap();
    let target: Place = [x, "(Radius)*(cos(Bearing))".into()];
    for (from, exact) in [
        (["(sin(Sweep))*((0)-(Radius))", "(Radius)*(cos(Sweep))"], true),
        (["(Radius)*(0.6)", "(Radius)*(0.8)"], true),
        (["(Radius)*(sin(Sweep))", "(Radius)*(cos(Other))"], false),
        (["(Other)*(sin(Sweep))", "(Other)*(cos(Sweep))"], false),
        (["(Radius)*(0.6)", "(Radius)*(0.9)"], false),
    ] {
        let from = from.map(str::to_owned);
        let mut path =
            Path { pivot: Some(["0".into(), "0".into()]), place: Some(from.clone()), began: Some(target.clone()), ..Default::default() };
        let mut profile = vec![target.clone(), from];
        path.curve(3000, &target, &mut b, &Frame::default(), &mut profile, Some(1.)).unwrap();
        assert_eq!(path.returned(&b) == Some(true), exact);
    }
}

#[test]
fn symmetric_arc_chain_closes_only_on_the_original_circle() {
    let mut b = Builder::new();
    b.shared.on = true;
    let centre: Place = ["Axis".into(), "Base".into()];
    let first: Place = ["(Axis)-(Span)".into(), "(Base)+(Rise)".into()];
    let right: Place = ["(Axis)+(Span)".into(), "(Base)+(Rise)".into()];
    let frame = Frame::default();
    for change in ["", "centre", "line", "radius"] {
        let mut path = Path { pivot: Some(centre.clone()), place: Some(right.clone()), began: Some(first.clone()), ..Default::default() };
        let mut profile = vec![first.clone(), right.clone()];
        let crown = ["Axis".into(), "(Base)+(Cap)".into()];
        path.curve(3000, &crown, &mut b, &frame, &mut profile, Some(1.)).unwrap();
        assert_ne!(path.place.as_ref(), Some(&crown));
        assert!(path.afresh().circle.is_none());
        let mut target = first.clone();
        match change {
            "centre" => path.pivot = Some(["Other".into(), "Base".into()]),
            "line" => {
                path.line(&crown, &frame, false);
                profile.push(crown);
            }
            "radius" => target[0] = "(Axis)-(Other)".into(),
            _ => {}
        }
        path.curve(3000, &target, &mut b, &frame, &mut profile, Some(1.)).unwrap();
        assert_eq!(path.place.as_ref() == Some(&target), change.is_empty(), "{change}");
        assert_eq!(path.returned(&b) == Some(true), change.is_empty(), "{change}");
        assert_eq!(path.turns.len(), 2);
    }
}

#[test]
fn symmetric_arc_keeps_the_chord_of_a_variable_semicircle() {
    let mut b = Builder::new();
    b.shared.on = true;
    let left = b.shared.named("((0)-(Span))-(Margin)".into(), 0).unwrap();
    let start: Place = [left, "0".into()];
    let mut path =
        Path { pivot: Some(["0".into(), "0".into()]), began: Some(start.clone()), place: Some(start.clone()), ..Default::default() };
    let mut profile = vec![start];
    path.curve(3000, &["(Margin)+(Span)".into(), "0".into()], &mut b, &Frame::default(), &mut profile, Some(1.)).unwrap();
    assert_eq!(profile.len(), 3);
    assert_eq!(path.turns[&0], -90.);
    assert_eq!(path.turns[&1], -90.);
    assert!(!path.unsettled(&b));
    assert_ne!(path.returned(&b), Some(true));
}

#[test]
fn tangent_step_keeps_both_variable_axes_without_expanding_their_squares() {
    let mut b = Builder::new();
    b.shared.on = true;
    let x = ["Width/8"; 35].join("+");
    let y = ["Height/8"; 35].join("+");
    let path = Path { place: Some(["0".into(), "0".into()]), heading: Some([x.clone(), y.clone()]), ..Default::default() };
    let end = path.onward(300, &["Depth".into(), "0".into()], &b).unwrap().unwrap();
    let names = b.shared.list.borrow();
    assert_eq!(names[0].1, x);
    assert_eq!(names[1].1, y);
    for value in &end {
        assert!(value.len() <= 900 && value.contains("Depth") && value.contains("sqrt("));
        assert!(value.contains(&names[0].0) && value.contains(&names[1].0));
    }
}

fn delta(a: Point, b: Point) -> Point {
    [a[0] - b[0], a[1] - b[1]]
}

fn known_or_needed(b: &Builder, x: &str) -> Result<()> {
    b.fixed::<f64>(x, "dynamic or missing arc start").map(|_| ())
}

fn length([x, y]: Point) -> f64 {
    x.hypot(y)
}

fn distance_mm([x, y]: Point, frame: &Frame) -> f64 {
    (0..3).map(|i| (1000. * (frame.axes[0][i] * x + frame.axes[1][i] * y)).powi(2)).sum::<f64>().sqrt()
}

fn unit(p: Point) -> Result<Point> {
    let len = length(p);
    if !len.is_finite() || len < 1e-12 {
        return Err("undefined polygon direction".into());
    }
    Ok([p[0] / len, p[1] / len])
}

fn less(a: &Place, b: &Place) -> Place {
    std::array::from_fn(|i| add(&a[i], &scale(&b[i], -1.)))
}

/// Code 3000 gives a point on the final ray. Reflections about either
/// centreline preserve the radius even when the centre and span both move.
/// A diameter requires opposite offsets on both axes. Try the original
/// expressions first, then expose at most one saved formula per coordinate.
fn symmetric(shared: &Shared, start: &Place, end: &[String], centre: &Place, diameter: bool) -> bool {
    let list = shared.list.borrow();
    (0..2).all(|i| {
        let matches = |[a, b, c]: [&str; 3]| {
            if !diameter && (a == b || algebra::together(a, -1., b) == Some(0.)) {
                return true;
            }
            let shift = scale(c, -1.);
            algebra::together(&add(a, &shift), 1., &add(b, &shift)) == Some(0.)
        };
        let raw = [start[i].as_str(), end[i].as_str(), centre[i].as_str()];
        if matches(raw) {
            return true;
        }
        let expanded = raw.map(|s| Shared::lookup(&list, s).unwrap_or(s));
        expanded != raw && matches(expanded)
    })
}

/// Factor an offset into its radius and direction. A sine and cosine
/// cancel only as a pair at the very same angle and scale. The sign of
/// either component is immaterial to the distance from the centre.
fn radial_length<'a>(names: &'a [(String, String)], p: &'a Place) -> Option<(f64, Vec<&'a str>)> {
    let (mut x, mut y) = (Vec::new(), Vec::new());
    let a = algebra::factors(names, &p[0], &mut x, &mut 64)?.abs();
    let b = algebra::factors(names, &p[1], &mut y, &mut 64)?.abs();
    if a == 0. {
        return Some((b, y));
    }
    if b == 0. {
        return Some((a, x));
    }
    if x.len() != y.len() {
        return None;
    }
    let mut unmatched = None;
    for (i, &term) in x.iter().enumerate() {
        if let Some(j) = y.iter().position(|&s| s == term) {
            y.swap_remove(j);
        } else if unmatched.replace(i).is_some() {
            return None;
        }
    }
    let length = if let Some(i) = unmatched {
        let u = x.swap_remove(i);
        let v = y.pop()?;
        let pair = |u: &str, v: &str| {
            let sin = u.strip_prefix("sin").and_then(algebra::inner);
            let cos = v.strip_prefix("cos").and_then(algebra::inner);
            sin.is_some() && sin == cos
        };
        if a != b || !(pair(u, v) || pair(v, u)) {
            return None;
        }
        a
    } else {
        a.hypot(b)
    };
    Some((length, x))
}

fn equal_radius(shared: &Shared, from: &Place, ray: &Place) -> bool {
    let names = shared.list.borrow();
    let Some((a, mut x)) = radial_length(&names, from) else { return false };
    let Some((b, mut y)) = radial_length(&names, ray) else { return false };
    x.sort_unstable();
    y.sort_unstable();
    a.is_finite() && a > 0. && (a - b).abs() <= 1e-12 * a && x == y
}

fn left([x, y]: &Place) -> Place {
    [scale(y, -1.), x.clone()]
}

fn dot(a: &Place, b: &Place) -> String {
    add(&product(&a[0], &b[0]), &product(&a[1], &b[1]))
}

/// The sum of two directions, each times its factor.
fn blend(a: &Place, by: &str, b: &Place, with: &str) -> Place {
    std::array::from_fn(|i| add(&product(&a[i], by), &product(&b[i], with)))
}

fn rotate([x, y]: Point, radians: f64) -> Point {
    let (s, c) = radians.sin_cos();
    [x * c - y * s, x * s + y * c]
}

impl Path {
    /// A path whose arcs become chords of so many degrees.
    pub(super) fn of_chords(degrees: f64) -> Self {
        Self { chord: Some(degrees), ..Self::default() }
    }

    /// The path of the next contour, which may still turn about the centre of the last one.
    pub(super) fn afresh(&self) -> Self {
        Self { centre: self.centre, pivot: self.pivot.clone(), chord: self.chord, ..Self::default() }
    }

    /// Round-off at a closing arc must not introduce a separate edge.
    pub(super) fn closed(&self, frame: &Frame) -> bool {
        self.after_arc && self.current.zip(self.first).is_some_and(|(a, b)| distance_mm(delta(a, b), frame) <= 1e-6)
    }

    /// Whether an arc by formulas has come back to where the contour began, if that is the same whatever the inputs.
    pub(super) fn returned(&self, b: &Builder) -> Option<bool> {
        let (end, start) = self.place.as_ref().zip(self.began.as_ref()).filter(|_| self.followed)?;
        let mut same = true;
        for (a, c) in end.iter().zip(start) {
            if a == c || Shared::lookup(&b.shared.list.borrow(), a) == Some(c.as_str()) {
                continue;
            }
            match algebra::together(a, -1., c) {
                Some(apart) if apart.abs() > 1e-9 => return Some(false),
                Some(_) => {}
                None if cases::settled(&b.shared, &b.guard, &format!("({a})<>({c})")) == Some(1.) => return Some(false),
                None if cases::separate(&b.shared, &b.guard, a, c) => return Some(false),
                None => same = false,
            }
        }
        same.then_some(true)
    }

    /// Whether an arc about a centre goes to right across it, half way round.
    fn half(&self, to: &[String], shared: &Shared) -> Option<()> {
        let (start, centre) = self.place.as_ref().zip(self.pivot.as_ref())?;
        if symmetric(shared, start, to, centre, true) {
            return Some(());
        }
        let (from, ray) = (less(start, centre), less(&[to[0].clone(), to[1].clone()], centre));
        let known = |place: Place| Some([number(&place[0]).ok()?, number(&place[1]).ok()?]);
        let (from, ray) = (unit(known(from)?).ok()?, unit(known(ray)?).ok()?);
        ((from[0] * ray[1] - from[1] * ray[0]).abs() < 1e-12 && from[0] * ray[0] + from[1] * ray[1] < 0.).then_some(())
    }

    /// A ring whose last edge is an arc ending where only its inputs say: it
    /// may or may not meet the first point.
    pub(super) fn unsettled(&self, b: &Builder) -> bool {
        self.followed && self.returned(b).is_none() && self.place.iter().flatten().any(|x| known_or_needed(b, x).is_err())
    }

    /// Endpoints written to six decimals in metres can differ slightly
    /// from a preceding arc. Snap only at the join and in final units.
    pub(super) fn line(&mut self, p: &[String], frame: &Frame, first: bool) -> bool {
        let next = number(&p[0]).ok().zip(number(&p[1]).ok()).map(|(x, y)| [x, y]);
        let direction = next.zip(self.current).map(|(b, a)| delta(b, a));
        if first {
            self.first = next;
            self.began = Some([p[0].clone(), p[1].clone()]);
        }
        let join = self.after_arc && direction.is_some_and(|d| distance_mm(d, frame) <= 0.002);
        if !join {
            self.tangent = direction;
            self.heading = self.place.as_ref().filter(|_| direction.is_none()).map(|start| less(&[p[0].clone(), p[1].clone()], start));
        }
        (self.after_arc, self.followed) = (false, false);
        self.circle = None;
        self.current = next;
        self.place = Some([p[0].clone(), p[1].clone()]);
        join
    }

    /// The end of a segment told from where the path has come: by a step, by a length and an angle, or by a length
    /// straight on.
    pub(super) fn onward(&self, code: i32, p: &[String], b: &Builder) -> Result<Option<Place>> {
        if !matches!(code, 100 | 200 | 300) {
            return Ok(None);
        }
        let start = self.place.as_ref().ok_or("missing polygon point")?;
        let step = match code {
            100 => [p[0].clone(), p[1].clone()],
            200 => {
                let turned = |name: &str, known: fn(f64) -> f64| {
                    let way = |degrees: f64| Some(known(degrees.to_radians())).filter(|x| x.abs() > 1e-12).unwrap_or_default();
                    number(&p[1]).map_or_else(|_| format!("{name}({})", p[1]), |degrees| way(degrees).to_string())
                };
                [turned("cos", f64::cos), turned("sin", f64::sin)].map(|part| product(&p[0], &part))
            }
            _ => match (&self.heading, self.tangent) {
                (_, Some(way)) => unit(way)?.map(|part| product(&p[0], &part.to_string())),
                (Some(way), None) => {
                    // A tangent after successive arcs may fit on each axis,
                    // while squaring both inline would exceed the formula limit.
                    let norm = |v: &Place| format!("sqrt({})", dot(v, v));
                    let mut size = norm(way);
                    let short;
                    let way = if b.shared.on && size.len() > 900 {
                        short = [b.shared.keep(way[0].clone())?, b.shared.keep(way[1].clone())?];
                        size = norm(&short);
                        &short
                    } else {
                        way
                    };
                    let size = b.shared.keep(size)?;
                    way.each_ref().map(|part| format!("({})/({size})", product(part, &p[0])))
                }
                _ => return Err("missing polygon tangent".into()),
            },
        };
        let on = |k: usize| {
            algebra::together(&start[k], 1., &step[k])
                .map_or_else(|| b.shared.keep(add(&start[k], &step[k])), |known| Ok(known.to_string()))
        };
        Ok(Some([on(0)?, on(1)?]))
    }

    /// An arc by its centre and a known turn, about places that follow inputs.
    fn follow(
        &mut self,
        degrees: f64,
        b: &mut Builder,
        frame: &Frame,
        profile: &mut Vec<[String; 2]>,
        direction: Option<f64>,
    ) -> Result<()> {
        let centre = self.pivot.as_ref().ok_or("missing polygon centre")?;
        let start = self.place.as_ref().ok_or("missing arc start")?;
        if !(1e-9..=360.).contains(&degrees.abs()) {
            return Err("invalid polygon arc".into());
        }
        let radial: [String; 2] = std::array::from_fn(|i| add(&start[i], &scale(&centre[i], -1.)));
        let steps = (degrees.abs() / if direction.is_some() { 120. } else { self.chord.unwrap_or(5.) }).ceil() as usize;
        if profile.len() + steps > 512 {
            return Err("polygon subdivision limit".into());
        }
        let mut end = start.clone();
        // A non-degenerate first arc with a fixed turn short of a full
        // circle always needs a closing chord, regardless of its radius.
        let needs_test = profile.len() > 1 || degrees.abs() == 360.;
        for i in 1..=steps {
            b.step()?;
            let (s, c) = (degrees * i as f64 / steps as f64).to_radians().sin_cos();
            let [s, c] = [s, c].map(|x| if x.abs() < 1e-12 { 0. } else { x });
            end = [
                add(&centre[0], &add(&scale(&radial[0], c), &scale(&radial[1], -s))),
                add(&centre[1], &add(&scale(&radial[0], s), &scale(&radial[1], c))),
            ];
            if let Some(sign) = direction {
                self.turns.insert(profile.len().checked_sub(1).ok_or("missing arc start")?, json!(sign * degrees / steps as f64));
            }
            profile.push(frame.arc_end(&b.shared, &end)?);
        }
        self.heading = Some(left(&less(&end, centre)).map(|v| scale(&v, degrees.signum())));
        (self.place, self.current, self.tangent, self.after_arc) = (Some(end), None, None, false);
        self.circle = None;
        self.followed = needs_test;
        Ok(())
    }

    /// Any arc whose place or turn follows inputs: one edge that turns by a formula, where the plane keeps circles round,
    /// and chords elsewhere.
    fn flex(
        &mut self,
        code: i32,
        p: &[String],
        b: &mut Builder,
        frame: &Frame,
        profile: &mut Vec<Place>,
        direction: Option<f64>,
    ) -> Result<()> {
        b.steps += 24;
        b.step()?;
        let keep = |v: String| b.shared.keep(v);
        let both = |[x, y]: Place| -> Result<Place> { Ok([keep(x)?, keep(y)?]) };
        let start = self.place.clone().ok_or("missing arc start")?;
        let arg = [p[0].clone(), p[1].clone()];
        let previous = self.circle.take();
        let (end, turn, heading, centre) = match code {
            1000 | 2000 => {
                let way = match (&self.heading, self.tangent) {
                    (_, Some(known)) => known.map(|x| x.to_string()),
                    (Some(way), None) => both(way.clone())?,
                    _ => return Err("missing polygon tangent".into()),
                };
                let size = keep(dot(&way, &way))?;
                if code == 1000 {
                    // The arc turns twice as far as its chord from its start,
                    // and leaves it the way it came, mirrored in the chord.
                    let chord = both(less(&arg, &start))?;
                    let (side, along) = (keep(dot(&left(&way), &chord))?, keep(dot(&way, &chord))?);
                    let span = keep(dot(&chord, &chord))?;
                    let turn = keep(format!("4*atan(({side})/(sqrt(({size})*({span}))+({along})))"))?;
                    let heading = blend(&chord, &keep(format!("2*({along})/({span})"))?, &way, "-1");
                    (arg, turn, heading, None)
                } else {
                    let [radius, turn] = &arg;
                    let (s, c) = (format!("sin({turn})"), format!("cos({turn})"));
                    let reach = keep(format!("if(({turn})<0,-1,1)*({radius})/sqrt({size})"))?;
                    let step = blend(&way, &s, &left(&way), &format!("1-{c}"));
                    let end = std::array::from_fn(|i| add(&start[i], &product(&step[i], &reach)));
                    let centre = both(blend(&start, "1", &left(&way), &reach))?;
                    (end, turn.clone(), blend(&way, &c, &left(&way), &s), Some(centre))
                }
            }
            3000 | 4000 => {
                let centre = self.pivot.clone().ok_or("missing polygon centre")?;
                let from = both(less(&start, &centre))?;
                let mut on_circle = false;
                let (to, turn) = if code == 3000 {
                    let ray = both(less(&arg, &centre))?;
                    let (near, far) = (keep(dot(&from, &from))?, keep(dot(&ray, &ray))?);
                    let (side, along) = (keep(dot(&left(&from), &ray))?, keep(dot(&from, &ray))?);
                    let turn = keep(format!("2*atan(({side})/(sqrt(({near})*({far}))+({along})))"))?;
                    // A point on a fixed-radius arc can move with the centre.
                    // Keep the exact endpoint of that arc, so its jamb remains
                    // vertical and its height is shared with the opposite one.
                    let radius_squared = |p: &Place| {
                        let x = algebra::together(&p[0], -1., &centre[0])?;
                        let y = algebra::together(&p[1], -1., &centre[1])?;
                        Some(x * x + y * y)
                    };
                    // Opposite offsets may differ by round-off after sums in metres.
                    on_circle = radius_squared(&start)
                        .is_some_and(|r| r.is_finite() && r > 0. && radius_squared(&arg).is_some_and(|s| (s - r).abs() <= 1e-12 * r))
                        || symmetric(&b.shared, &start, &arg, &centre, false)
                        || equal_radius(&b.shared, &from, &ray);
                    // A radial arc projects onto its starting circle. A
                    // second arc about the same centre still has that
                    // radius, even if its start now contains a square root.
                    // Keep the actual start for its angle and tangent.
                    let first = previous.filter(|(pivot, _)| pivot == &centre).map(|(_, p)| p);
                    if !on_circle && let Some(p) = &first {
                        on_circle = symmetric(&b.shared, p, &arg, &centre, false) || equal_radius(&b.shared, &less(p, &centre), &ray);
                    }
                    self.circle = Some((centre.clone(), first.unwrap_or_else(|| start.clone())));
                    if on_circle {
                        (ray, turn)
                    } else {
                        let factor = keep(format!("sqrt(({near})/({far}))"))?;
                        (ray.map(|v| product(&v, &factor)), turn)
                    }
                } else {
                    let turn = arg[1].clone();
                    (blend(&from, &format!("cos({turn})"), &left(&from), &format!("sin({turn})")), turn)
                };
                let forward = keep(format!("if(({turn})<0,-1,1)"))?;
                let heading = left(&to).map(|v| product(&v, &forward));
                let end = if on_circle { arg } else { std::array::from_fn(|i| add(&centre[i], &to[i])) };
                (end, turn, heading, Some(centre))
            }
            _ => return Err(format!("unsupported polygon code {code}")),
        };
        let (end, heading) = (both(end)?, both(heading)?);
        if let Some(sign) = direction {
            self.turns.insert(profile.len().checked_sub(1).ok_or("missing arc start")?, json!(scale(&turn, sign)));
        } else {
            // How far it turns only the inputs say.
            let steps = number(&turn).map_or(24, |turn| (turn.abs().min(360.) / self.chord.unwrap_or(5.)).ceil().max(1.) as usize);
            if profile.len() + steps > 512 {
                return Err("polygon subdivision limit".into());
            }
            let from = both(less(&start, centre.as_ref().unwrap_or(&end)))?;
            for i in 1..steps {
                let part = i as f64 / steps as f64;
                let place = if let Some(centre) = &centre {
                    let [c, s] = ["cos", "sin"].map(|f| format!("{f}({})", scale(&turn, part)));
                    let (c, s) = (b.shared.keep(c)?, b.shared.keep(s)?);
                    let to = blend(&from, &c, &left(&from), &s);
                    std::array::from_fn(|k| add(&centre[k], &to[k]))
                } else {
                    // The chord up to there is the whole one turned back by half of what is left, and shorter.
                    let back = scale(&turn, (part - 1.) / 2.);
                    let (half, whole) = (scale(&turn, part / 2.), scale(&turn, 0.5));
                    let short = b.shared.keep(format!("if(abs({turn})<0.000001,{part},sin({half})/sin({whole}))"))?;
                    let (c, s) = (b.shared.keep(format!("0-cos({back})"))?, b.shared.keep(format!("0-sin({back})"))?);
                    let to = blend(&from, &c, &left(&from), &s);
                    std::array::from_fn(|k| add(&start[k], &product(&to[k], &short)))
                };
                let [x, y] = both(place)?;
                profile.push(frame.profile(&mm(&x), &mm(&y))?);
            }
        }
        profile.push(frame.arc_end(&b.shared, &end)?);
        (self.current, self.tangent, self.after_arc) = (None, None, false);
        (self.place, self.heading, self.followed) = (Some(end), Some(heading), code != 1000);
        Ok(())
    }

    pub(super) fn curve(
        &mut self,
        code: i32,
        p: &[String],
        b: &mut Builder,
        frame: &Frame,
        profile: &mut Vec<[String; 2]>,
        direction: Option<f64>,
    ) -> Result<()> {
        let known = |i: usize| b.fixed::<f64>(&p[i], "dynamic polygon arc");
        let fixed = |i: usize| number(&p[i]).is_ok();
        let away = match code {
            1000 | 2000 => self.tangent.is_none(),
            3000 | 4000 => self.centre.is_none(),
            _ => false,
        };
        if code == 3000 && self.half(p, &b.shared).is_some() {
            // Either way round is as near. Arched windows draw theirs from left to right, over the top.
            return self.follow(-180., b, frame, profile, direction);
        }
        match code {
            800 | 900 if !(fixed(0) && fixed(1)) => {
                if code == 800 {
                    (self.tangent, self.heading) = (None, Some([p[0].clone(), p[1].clone()]));
                } else {
                    self.centre = None;
                }
                return Ok(());
            }
            800 | 900 => {}
            4000 if fixed(1) && (away || self.current.is_none()) => {
                let degrees = known(1)?;
                return self.follow(degrees, b, frame, profile, direction);
            }
            _ if away || self.current.is_none() || !fixed(0) || !fixed(1) => {
                return self.flex(code, p, b, frame, profile, direction);
            }
            _ => {}
        }
        // Of a turn about a centre only the angle counts.
        let arg = [if code == 4000 { 0. } else { known(0)? }, known(1)?];
        match code {
            800 => {
                self.tangent = Some(unit(arg)?);
                return Ok(());
            }
            900 => {
                self.centre = Some(arg);
                return Ok(());
            }
            _ => {}
        }
        let Some(start) = self.current else {
            self.place.iter().flatten().try_for_each(|x| known_or_needed(b, x))?;
            return Err("dynamic or missing arc start".into());
        };
        let (origin, angle) = match code {
            1000 | 2000 => {
                let [tx, ty] = unit(self.tangent.ok_or("missing polygon tangent")?)?;
                let signed_radius = if code == 1000 {
                    let [x, y] = delta(arg, start);
                    let projection = tx * y - ty * x;
                    if projection.abs() < 1e-12 {
                        // Straight ahead there is nothing to turn.
                        if self.line(p, frame, false) {
                            profile.pop();
                        }
                        profile.push(frame.profile(&mm(&p[0]), &mm(&p[1]))?);
                        return Ok(());
                    }
                    (x * x + y * y) / (2. * projection)
                } else {
                    if arg[0] <= 0. {
                        return Err("invalid arc radius".into());
                    }
                    arg[0] * arg[1].signum()
                };
                let centre = [start[0] - ty * signed_radius, start[1] + tx * signed_radius];
                let sweep = if code == 1000 {
                    let [x, y] = delta(arg, start);
                    2. * (tx * y - ty * x).atan2(tx * x + ty * y)
                } else {
                    arg[1].to_radians()
                };
                (centre, sweep)
            }
            3000 | 4000 => {
                let centre = self.centre.ok_or("missing polygon centre")?;
                let angle = if code == 3000 {
                    let [ax, ay] = delta(start, centre);
                    let [bx, by] = unit(delta(arg, centre))?;
                    let turn = (ax * by - ay * bx).atan2(ax * bx + ay * by);
                    if (turn.abs() - std::f64::consts::PI).abs() < 1e-12 {
                        return Err("ambiguous semicircle".into());
                    }
                    turn
                } else {
                    arg[1].to_radians()
                };
                (centre, angle)
            }
            _ => return Err(format!("unsupported polygon code {code}")),
        };
        let radial = delta(start, origin);
        if angle.abs() < 1e-10 || length(radial) < 1e-10 {
            return Ok(());
        }
        if length(radial) > 1e6 || angle.abs() > std::f64::consts::TAU + 1e-9 {
            return Err("invalid polygon arc".into());
        }
        // Keep arc endpoints for a native sketch. Split long turns so a
        // nearly complete circle cannot collapse to a zero-length edge.
        let span = if direction.is_some() { 120. } else { self.chord.unwrap_or(5.) };
        let mut steps = (angle.to_degrees().abs() / span).ceil() as usize;
        // An outline of many arcs has coarser ones.
        if direction.is_none() && profile.len() + steps > 256 {
            steps = steps.div_ceil(4);
        }
        if profile.len() + steps > 1024 {
            return Err("polygon subdivision limit".into());
        }
        for i in 1..=steps {
            b.step()?;
            let [x, y] = rotate(radial, angle * i as f64 / steps as f64);
            let mut end = [origin[0] + x, origin[1] + y];
            if i == steps {
                // Keep shared vertices bit-identical when the supplied
                // endpoint already lies on the radius.
                if (code == 1000 || code == 3000) && length(delta(end, arg)) < 1e-10 {
                    end = arg;
                }
                self.current = Some(end);
                self.place = Some(end.map(|x| x.to_string()));
                (self.after_arc, self.heading) = (true, None);
                self.tangent = Some([-y * angle.signum(), x * angle.signum()]);
            }
            if let Some(sign) = direction {
                self.turns
                    .insert(profile.len().checked_sub(1).ok_or("missing arc start")?, json!(sign * angle.to_degrees() / steps as f64));
            }
            profile.push(frame.profile(&mm(&end[0].to_string()), &mm(&end[1].to_string()))?);
        }
        Ok(())
    }
}
