//! Affine placement in the imported object's local millimetres. Axes are
//! columns. A translation can depend on inputs even when the basis is fixed.
use super::*;

pub(super) fn coordinate(shared: &Shared, test: &str, a: &str, b: &str) -> Result<String> {
    if a == b {
        return Ok(a.to_owned());
    }
    let a = shared.keep(a.to_owned())?;
    let b = shared.keep(b.to_owned())?;
    shared.keep(format!("if({test},{a},{b})"))
}

/// A conditional transform must be idle on its other branch, including
/// the origin, which can refer to an input defined only on this branch.
pub(super) fn guard_step(shared: &Shared, test: &str, on: bool, step: &mut Value) -> Result<()> {
    let (kind, amount, idle) = if step.get("turn").is_some() {
        ("turn", "degrees", "0")
    } else if step.get("scale").is_some() {
        ("scale", "by", "1")
    } else {
        return Err("conditional face transform".into());
    };
    let gate = |value: &mut Value, idle: &str| -> Result<()> {
        let active = value.as_str().ok_or("conditional face transform")?;
        let (a, b) = if on { (active, idle) } else { (idle, active) };
        *value = Value::String(coordinate(shared, test, a, b)?);
        Ok(())
    };
    gate(&mut step[kind][amount], idle)?;
    for at in step[kind]["origin"].as_array_mut().ok_or("conditional face transform")? {
        gate(at, "0")?;
    }
    Ok(())
}

#[derive(Clone, PartialEq)]
pub(super) struct Frame {
    pub(super) at: [String; 3],
    pub(super) axes: [[f64; 3]; 3],
    /// Steps of the finished form that inputs drive, outermost first. They
    /// act on what `at` and `axes` have placed.
    pub(super) transforms: Vec<Value>,
    /// The plan's own axes, once an input turns or scales them.
    plan: Option<Plan>,
}

/// Local plan axes as formulas. Marks have no transforms of their own, so
/// each of their coordinates is written out.
#[derive(Clone, PartialEq)]
struct Plan {
    axes: [[String; 2]; 2],
    round: Option<Round>,
}

/// How a circle comes through axes that keep it round.
#[derive(Clone, PartialEq)]
struct Round {
    scale: String,
    degrees: String,
    mirrored: bool,
}

/// How many sides the script draws a circle with.
pub(super) fn sides(b: &Builder) -> Value {
    let sides = b.vars.get(RESOL).map_or("36", String::as_str);
    number(sides).map_or_else(|_| json!(format!("round(max(3,min(256,{sides})))")), |n| json!(n.round().clamp(3., 256.)))
}

pub(super) const LEVEL: [[f64; 3]; 3] = [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]];

impl Default for Frame {
    fn default() -> Self {
        Self { at: ["0".into(), "0".into(), "0".into()], axes: LEVEL, transforms: Vec::new(), plan: None }
    }
}

impl Frame {
    /// Where a door or a window starts to draw its model and its plan: in the middle of the wall's `face`, the model's y up
    /// and its z into the wall.
    pub(super) fn on_wall(face: &str) -> [Self; 2] {
        let upright = [[1., 0., 0.], [0., 0., 1.], [0., -1., 0.]];
        [upright, LEVEL].map(|axes| Self { at: ["0".into(), face.into(), "0".into()], axes, ..Self::default() })
    }
}

pub(super) fn scale(a: &str, x: f64) -> String {
    if x == 0. || a == "0" {
        return "0".into();
    }
    if x == 1. {
        return a.into();
    }
    if let Ok(n) = number(a) {
        return (n * x).to_string();
    }
    format!("({a})*({x})")
}

pub(super) fn product(a: &str, b: &str) -> String {
    match (number(a), number(b)) {
        (Ok(x), _) => scale(b, x),
        (_, Ok(x)) => scale(a, x),
        _ => format!("({a})*({b})"),
    }
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

pub(super) fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn square(a: [f64; 3], b: [f64; 3]) -> bool {
    dot(a, b).abs() <= 1e-10 * norm(a) * norm(b)
}

fn determinant([x, y, z]: [[f64; 3]; 3]) -> f64 {
    x[0] * (y[1] * z[2] - y[2] * z[1]) - x[1] * (y[0] * z[2] - y[2] * z[0]) + x[2] * (y[0] * z[1] - y[1] * z[0])
}

impl Frame {
    /// Defer what an input drives. The static basis still maps all subsequent
    /// translations, and the object evaluates the steps from innermost to
    /// outermost, including their translated pivots.
    pub(super) fn model_transform(&mut self, op: &str, values: &[String]) -> Result<()> {
        let turn = ["rotx", "roty", "rotz"].iter().position(|name| *name == op);
        if let (Some(k), [angle]) = (turn, values) {
            // Preserve the existing direct profile for fixed plan rotations
            // and right-angle sections. They need no extra work at runtime.
            if number(angle).is_ok_and(|a| k == 2 || a.rem_euclid(90.) == 0.) {
                return self.transform(op, values);
            }
            self.straighten()?;
            // A reflected basis turns the other way about the same line.
            let sign = determinant(self.axes).signum() / norm(self.axes[k]);
            return self.defer(json!({"turn":{"axis":self.axes[k].map(|x| x * sign),"origin":self.at,"degrees":angle}}));
        }
        if let ("rot", [x, y, z, angle]) = (op, values) {
            let mut axis = [0.; 3];
            for (by, own) in [x, y, z].into_iter().zip(self.axes) {
                let by = number(by).map_err(|_| "dynamic rot")?;
                for (sum, k) in axis.iter_mut().zip(own) {
                    *sum += by * k;
                }
            }
            if norm(axis) < 1e-9 {
                return Err("undefined axis of rot".into());
            }
            self.straighten()?;
            let sign = determinant(self.axes).signum() / norm(axis);
            return self.defer(json!({"turn":{"axis":axis.map(|x| x * sign),"origin":self.at,"degrees":angle}}));
        }
        let factors: &[(usize, &String)] = match (op, values) {
            ("mul", [x, y, z]) => &[(0, x), (1, y), (2, z)],
            ("mul2", [x, y]) => &[(0, x), (1, y)],
            ("mulx", [x]) => &[(0, x)],
            ("muly", [y]) => &[(1, y)],
            ("mulz", [z]) => &[(2, z)],
            _ => return self.transform(op, values),
        };
        if factors.iter().all(|(_, by)| number(by).is_ok()) {
            return self.transform(op, values);
        }
        let [x, y, z] = self.axes;
        if !(square(x, y) && square(x, z) && square(y, z)) {
            self.straighten()?;
        }
        for &(k, by) in factors {
            if number(by).is_ok() {
                self.transform(["mulx", "muly", "mulz"][k], std::slice::from_ref(by))?;
            } else {
                let length = norm(self.axes[k]);
                self.stretch(self.axes[k].map(|x| x / length), by)?;
            }
        }
        Ok(())
    }

    /// Stretch what is drawn `by` so many times along `axis` from where the axes are. How far off they are across it does not matter.
    fn stretch(&mut self, axis: [f64; 3], by: &str) -> Result<()> {
        let origin: [&str; 3] = std::array::from_fn(|i| if axis[i] == 0. { "0" } else { &self.at[i] });
        let step = json!({"scale":{"axis":axis,"origin":origin,"by":by}});
        self.defer(step)
    }

    fn defer(&mut self, step: Value) -> Result<()> {
        if self.transforms.len() >= 32 {
            return Err("transform limit".into());
        }
        self.transforms.push(step);
        Ok(())
    }

    /// Leave a static basis of equal square axes, and defer what else it did
    /// as scales along its principal directions. A turn follows the scales
    /// around it, so a sheared or uneven basis cannot be turned in place.
    fn straighten(&mut self) -> Result<()> {
        if self.radius("1", true).is_ok() {
            return Ok(());
        }
        // One-sided Jacobi: turn pairs of columns until all are square. The
        // turned columns are the principal directions times their scales.
        let (mut columns, mut turned) = (self.axes, LEVEL);
        for _ in 0..32 {
            let mut done = true;
            for [p, q] in [[0, 1], [0, 2], [1, 2]] {
                let (a, b) = (columns[p], columns[q]);
                let skew = dot(a, b);
                if skew.abs() <= 1e-14 * norm(a) * norm(b) {
                    continue;
                }
                done = false;
                let tau = (dot(b, b) - dot(a, a)) / (2. * skew);
                // Normalising a cut direction can put equal column lengths on
                // either side of the tie. Keep the positive root near 45 degrees
                // so a replay uses the same principal scales and profile basis.
                let t =
                    if tau.abs() <= 1e-12 { tau.hypot(1.) - tau } else { (if tau < 0. { -1. } else { 1. }) / (tau.abs() + tau.hypot(1.)) };
                let c = 1. / t.hypot(1.);
                for m in [&mut columns, &mut turned] {
                    let (a, b) = (m[p], m[q]);
                    m[p] = std::array::from_fn(|i| c * a[i] - c * t * b[i]);
                    m[q] = std::array::from_fn(|i| c * t * a[i] + c * b[i]);
                }
            }
            if done {
                break;
            }
        }
        let lengths = columns.map(norm);
        let same = |a: f64, b: f64| (a - b).abs() <= 1e-12 * a;
        let alike = |k: &usize| lengths.iter().filter(|v| same(lengths[*k], **v)).count();
        let base = (0..3).rev().max_by_key(alike).map_or(1., |k| lengths[k]);
        for (column, length) in columns.iter().zip(lengths) {
            if !same(base, length) {
                self.stretch(column.map(|x| x / length), &(length / base).to_string())?;
            }
        }
        self.axes =
            std::array::from_fn(|j| std::array::from_fn(|i| (0..3).map(|k| columns[k][i] / lengths[k] * turned[k][j]).sum::<f64>() * base));
        Ok(())
    }

    /// Defer the turn of equal square axes too, leaving them along the
    /// object's own. A reflection stays as a downward Z.
    fn unturn(&mut self) -> Result<()> {
        self.straighten()?;
        let length = norm(self.axes[0]);
        let sign = determinant(self.axes).signum();
        let mut r = self.axes.map(|axis| axis.map(|x| x / length));
        r[2] = r[2].map(|x| x * sign);
        let axis = [r[1][2] - r[2][1], r[2][0] - r[0][2], r[0][1] - r[1][0]];
        let (sine, cosine) = (norm(axis), r[0][0] + r[1][1] + r[2][2] - 1.);
        if sine > 1e-14 || cosine < 0. {
            // Half a turn has no such axis: read it off the longest column.
            let axis = if sine > 1e-7 {
                axis.map(|x| x / sine)
            } else {
                let k = (0..3).max_by(|&a, &b| r[a][a].total_cmp(&r[b][b])).unwrap_or(0);
                let mut half = r[k];
                half[k] += 1.;
                let length = norm(half);
                half.map(|x| x / length)
            };
            self.defer(json!({"turn":{"axis":axis,"origin":self.at,"degrees":sine.atan2(cosine).to_degrees().to_string()}}))?;
        }
        self.axes = [[length, 0., 0.], [0., length, 0.], [0., 0., length * sign]];
        Ok(())
    }

    /// The same placement, with whatever an extrusion or a round form can't
    /// take from the static basis deferred to the finished form.
    pub(super) fn workable(&self, round: bool) -> Result<Self> {
        let mut frame = self.clone();
        if frame.plane().is_err() || round && frame.radius("1", false).is_err() {
            frame.straighten()?;
        }
        if frame.plane().is_err() {
            frame.unturn()?;
        }
        Ok(frame)
    }

    /// Place a form already drawn in these axes, in millimetres, by
    /// deferring all of the placement.
    pub(super) fn hold(&self, form: &mut Value) -> Result<()> {
        let mut frame = self.clone();
        frame.unturn()?;
        if frame.at.iter().any(|v| v != "0") {
            frame.defer(json!({"move":frame.at}))?;
        }
        for (k, axis) in LEVEL.into_iter().enumerate() {
            let by = frame.axes[k][k];
            if (by - 1.).abs() > 1e-12 {
                frame.defer(json!({"scale":{"axis":axis,"origin":[0, 0, 0],"by":by.to_string()}}))?;
            }
        }
        for step in form["transforms"].as_array().into_iter().flatten() {
            frame.defer(step.clone())?;
        }
        frame.orient(form);
        Ok(())
    }

    pub(super) fn orient(&self, form: &mut Value) {
        if !self.transforms.is_empty() {
            form["transforms"] = json!(self.transforms);
        }
    }

    /// Name what has grown long, so that no chain of movements outgrows a formula.
    pub(super) fn share(&mut self, shared: &Shared) -> Result<()> {
        let plan = self.plan.iter_mut().flat_map(|plan| {
            plan.axes.iter_mut().flatten().chain(plan.round.iter_mut().flat_map(|round| [&mut round.scale, &mut round.degrees]))
        });
        for v in self.at.iter_mut().chain(plan) {
            if v.len() > 160 {
                *v = shared.keep(std::mem::take(v))?;
            }
        }
        Ok(())
    }

    /// This frame where `test` holds and `other` where it doesn't, if they
    /// differ by a movement alone.
    pub(super) fn or_moved(&self, test: &str, other: &Self) -> Option<Self> {
        if self.axes != other.axes || self.transforms != other.transforms || self.plan != other.plan {
            return None;
        }
        let mut frame = self.clone();
        for (a, b) in frame.at.iter_mut().zip(&other.at) {
            if a != b {
                *a = limited(format!("if({test},{a},{b})")).ok()?;
            }
        }
        Some(frame)
    }

    /// Two model branches can turn around parallel lines through different
    /// points. Keep the order and axis of each deferred turn and select
    /// the pivot, angle and final offset with the same branch condition.
    fn model_turns(&self, shared: &Shared, test: &str, other: &Self) -> Option<Self> {
        let on = self.transforms.len() >= other.transforms.len();
        let (long, short) = if on { (self, other) } else { (other, self) };
        let tail = &long.transforms[short.transforms.len()..];
        if tail.iter().any(|step| step.get("turn").is_none()) {
            return None;
        }
        let select = |a: &mut Value, b: &Value| -> Option<()> {
            if a != b {
                let choice = coordinate(shared, test, a.as_str()?, b.as_str()?).ok()?;
                *a = Value::String(choice);
            }
            Some(())
        };
        let mut frame = self.clone();
        for (lhs, rhs) in frame.transforms.iter_mut().zip(&other.transforms) {
            if lhs == rhs {
                continue;
            }
            let (a, b) = (lhs.get_mut("turn")?, rhs.get("turn")?);
            if a.get("axis")? != b.get("axis")? {
                return None;
            }
            select(a.get_mut("degrees")?, b.get("degrees")?)?;
            for i in 0..3 {
                select(a.get_mut("origin")?.get_mut(i)?, b.get("origin")?.get(i)?)?;
            }
        }
        // An ADD and a ROT can occupy the same stack slot on two
        // branches. Do not insert or remove a slot that DEL can address.
        if !on {
            frame.transforms.extend_from_slice(tail);
        }
        for step in &mut frame.transforms[short.transforms.len()..] {
            guard_step(shared, test, on, step).ok()?;
        }
        for (a, b) in frame.at.iter_mut().zip(&other.at) {
            *a = coordinate(shared, test, a, b).ok()?;
        }
        Some(frame)
    }

    /// For plan turns, select the actual axes and the corresponding arc
    /// and text directions. Different scales and reflections stay separate.
    pub(super) fn or_turned(&self, shared: &Shared, test: &str, other: &Self) -> Option<Self> {
        if self.axes != other.axes {
            return None;
        }
        if self.plan.is_none() && other.plan.is_none() {
            return self.model_turns(shared, test, other);
        }
        if self.transforms != other.transforms {
            return None;
        }
        let mut frame = self.clone();
        let (a, b) = (frame.plan.as_mut()?, other.plan.as_ref()?);
        let (one, two) = (a.round.as_mut()?, b.round.as_ref()?);
        if one.scale != two.scale || one.mirrored != two.mirrored {
            return None;
        }
        let left = frame.at.iter_mut().chain(a.axes.iter_mut().flatten()).chain([&mut one.degrees]);
        let right = other.at.iter().chain(b.axes.iter().flatten()).chain([&two.degrees]);
        for (x, y) in left.zip(right) {
            if x != y {
                *x = limited(format!("if({test},{x},{y})")).ok()?;
            }
        }
        Some(frame)
    }

    /// The plan's axes turned or scaled, as formulas once an input drives them.
    pub(super) fn plan_transform(&mut self, op: &str, args: &[String]) -> Result<()> {
        if self.plan.is_none() && args.iter().all(|a| number(a).is_ok()) {
            return self.transform(op, args);
        }
        if !matches!((op, args.len()), ("rot2", 1) | ("mul2", 2)) {
            return Err(format!("dynamic {op}"));
        }
        let mut plan = match self.plan.take() {
            Some(plan) => plan,
            None => {
                let [x, y, _] = self.axes;
                let round = self.radius("1", false).ok().map(|scale| Round {
                    scale,
                    degrees: x[1].atan2(x[0]).to_degrees().to_string(),
                    mirrored: x[0] * y[1] < x[1] * y[0],
                });
                Plan { axes: [x, y].map(|axis| [axis[0].to_string(), axis[1].to_string()]), round }
            }
        };
        let [x, y] = plan.axes.clone();
        match args {
            [angle] => {
                let [cos, sin] = match number(angle) {
                    Ok(a) => [a.to_radians().cos().to_string(), a.to_radians().sin().to_string()],
                    Err(_) => [format!("cos({angle})"), format!("sin({angle})")],
                };
                let mixed = |a: &[String; 2], b: &[String; 2], sine: &str| {
                    std::array::from_fn(|i| add(&product(&a[i], &cos), &product(&b[i], sine)))
                };
                plan.axes = [mixed(&x, &y, &sin), mixed(&y, &x, &scale(&sin, -1.))];
                if let Some(round) = &mut plan.round {
                    round.degrees = add(&round.degrees, &scale(angle, if round.mirrored { -1. } else { 1. }));
                }
            }
            [kx, ky] => {
                plan.axes = [x.map(|v| product(&v, kx)), y.map(|v| product(&v, ky))];
                let fixed = number(kx).ok().zip(number(ky).ok());
                plan.round = plan.round.filter(|_| kx == ky || fixed.is_some_and(|(x, y)| x.abs() == y.abs())).map(|mut round| {
                    round.scale = product(&round.scale, &number(kx).map_or_else(|_| format!("abs({kx})"), |k| k.abs().to_string()));
                    // A reflection of the local X puts the start of an arc on
                    // the other side, and one axis alone turns it backwards.
                    let half = number(kx).map_or_else(|_| format!("if({kx}<0,180,0)"), |k| if k < 0. { "180" } else { "0" }.into());
                    round.degrees = add(&round.degrees, &half);
                    round.mirrored ^= fixed.is_some_and(|(x, y)| (x < 0.) != (y < 0.));
                    round
                });
            }
            _ => return Err(format!("dynamic {op}")),
        }
        for v in plan.axes.iter().flatten() {
            limited(v.clone())?;
        }
        self.plan = Some(plan);
        Ok(())
    }

    /// Direction of the text baseline after the local plan operations.
    pub(super) fn baseline(&self, angle: &str, shared: &Shared) -> Result<String> {
        if let Some(round) = self.plan.as_ref().and_then(|plan| plan.round.as_ref()) {
            return limited(add(&round.degrees, &scale(angle, if round.mirrored { -1. } else { 1. })));
        }
        let [x, y, _] = self.axes;
        if self.plan.is_none() && self.radius("1", false).is_ok() {
            let start = x[1].atan2(x[0]).to_degrees().to_string();
            return limited(add(&start, &scale(angle, if x[0] * y[1] < x[1] * y[0] { -1. } else { 1. })));
        }
        // Under a non-uniform stretch the direction changes with the input angle.
        // Transform the unit baseline, keeping the type's size in paper space.
        let axes = self.plan.as_ref().map_or_else(|| [x, y].map(|v| [v[0].to_string(), v[1].to_string()]), |plan| plan.axes.clone());
        let [cos, sin] = match number(angle) {
            Ok(degrees) => [degrees.to_radians().cos().to_string(), degrees.to_radians().sin().to_string()],
            Err(_) => [format!("cos({angle})"), format!("sin({angle})")],
        };
        let direction = |i: usize| shared.named(add(&product(&axes[0][i], &cos), &product(&axes[1][i], &sin)), 64);
        let (u, v) = (direction(0)?, direction(1)?);
        if let (Ok(x), Ok(y)) = (number(&u), number(&v)) {
            return Ok(y.atan2(x).to_degrees().to_string());
        }
        // The native if evaluates only the selected branch, including at a vertical baseline.
        shared.keep(format!("if(({u})=0,if(({v})<0,-90,if(({v})>0,90,0)),atan(({v})/({u}))+if(({u})<0,180,0))"))
    }

    /// A plan arc in degrees, or its chords where the axes make it an ellipse.
    pub(super) fn arc(&self, centre: [&str; 2], radius: &str, turn: [&str; 2]) -> Result<Value> {
        let [x, y] = self.profile(centre[0], centre[1])?;
        let full = turn == ["0", "360"];
        let circle = match &self.plan {
            Some(plan) => plan.round.as_ref().map(|round| {
                let [from, to] = if full {
                    turn.map(str::to_owned)
                } else if round.mirrored {
                    [turn[1], turn[0]].map(|a| add(&round.degrees, &scale(a, -1.)))
                } else {
                    turn.map(|a| add(&round.degrees, a))
                };
                (product(radius, &round.scale), from, to)
            }),
            None => self.radius(radius, false).ok().map(|r| {
                let [from, to] = if full { turn.map(str::to_owned) } else { self.angles(turn[0], turn[1]) };
                (r, from, to)
            }),
        };
        if let Some((radius, from, to)) = circle {
            return Ok(json!({"arc":{"centre":[x, y],"radius":radius,"from":from,"to":to}}));
        }
        Ok(json!({"line":self.chords(centre, radius, turn)?}))
    }

    /// The points along an arc, one every six degrees where its angles are known.
    pub(super) fn chords(&self, centre: [&str; 2], radius: &str, turn: [&str; 2]) -> Result<Vec<[String; 2]>> {
        let fixed = number(turn[0]).ok().zip(number(turn[1]).ok());
        let steps = fixed.map_or(63, |(a, b)| (((b - a).abs().min(360.) / 6.).ceil() as usize).max(1));
        let mut line = Vec::with_capacity(steps + 1);
        for i in 0..=steps {
            let t = i as f64 / steps as f64;
            let [c, s] = match fixed {
                Some((a, b)) => {
                    let (s, c) = (a + (b - a) * t).to_radians().sin_cos();
                    [c, s].map(|v| scale(radius, v))
                }
                None => {
                    let angle = add(&scale(turn[0], 1. - t), &scale(turn[1], t));
                    ["cos", "sin"].map(|f| product(radius, &format!("{f}({angle})")))
                }
            };
            line.push(self.profile(&add(centre[0], &c), &add(centre[1], &s))?);
        }
        Ok(line)
    }

    pub(super) fn transform(&mut self, op: &str, args: &[String]) -> Result<()> {
        let [a, b, c] = &self.axes;
        let scalar = |v: &String| number(v).map_err(|_| format!("dynamic {op}"));
        let factors = match (op, args) {
            ("xform", [_, _, _, tx, _, _, _, ty, _, _, _, tz]) => {
                // Rows in the source describe a new local basis and origin
                // relative to the current frame. Only translations are lengths.
                let mut axes = [[0.; 3]; 3];
                for (col, axis) in axes.iter_mut().enumerate() {
                    for (row, old) in self.axes.iter().enumerate() {
                        let factor = scalar(&args[row * 4 + col])?;
                        for (v, base) in axis.iter_mut().zip(old) {
                            *v += factor * base;
                        }
                    }
                    if !(1e-6..=1e6).contains(&norm(*axis)) {
                        return Err("scaling limit".into());
                    }
                }
                if determinant(axes).abs() <= 1e-12 * axes.map(norm).iter().product::<f64>() {
                    return Err("singular xform".into());
                }
                self.at = self.point(&mm(tx), &mm(ty), &mm(tz));
                self.axes = axes;
                return Ok(());
            }
            ("rot2" | "rotx" | "roty" | "rotz", [angle]) => {
                let t = scalar(angle)?.rem_euclid(360.).to_radians();
                let (s, c) = t.sin_cos();
                let (u, v) = match op {
                    "rotx" => (1, 2),
                    "roty" => (2, 0),
                    _ => (0, 1),
                };
                let (x, y) = (self.axes[u], self.axes[v]);
                for i in 0..3 {
                    self.axes[u][i] = x[i] * c + y[i] * s;
                    self.axes[v][i] = y[i] * c - x[i] * s;
                }
                return Ok(());
            }
            ("mul", [x, y, z]) => [scalar(x)?, scalar(y)?, scalar(z)?],
            ("mul2", [x, y]) => [scalar(x)?, scalar(y)?, 1.],
            ("mulx", [x]) => [scalar(x)?, 1., 1.],
            ("muly", [y]) => [1., scalar(y)?, 1.],
            ("mulz", [z]) => [1., 1., scalar(z)?],
            _ => return Err(format!("invalid arguments for {op}")),
        };
        let axes = [*a, *b, *c];
        for (i, k) in factors.into_iter().enumerate() {
            self.axes[i] = axes[i].map(|v| v * k);
            if !(1e-6..=1e6).contains(&norm(self.axes[i])) {
                return Err("scaling limit".into());
            }
        }
        Ok(())
    }

    pub(super) fn point(&self, x: &str, y: &str, z: &str) -> [String; 3] {
        let mut p = self.at.clone();
        if let Some(plan) = &self.plan {
            for (axis, d) in plan.axes.iter().zip([x, y]) {
                for (i, k) in axis.iter().enumerate() {
                    p[i] = add(&p[i], &product(d, k));
                }
            }
            return p;
        }
        for (axis, d) in self.axes.iter().zip([x, y, z]) {
            for (i, k) in axis.iter().enumerate() {
                if k.abs() > 1e-12 {
                    p[i] = add(&p[i], &scale(d, *k))
                }
            }
        }
        p
    }

    /// Convert a sweep normal to an OAS reference plane. Reject an inclined
    /// profile instead of projecting its geometry onto the ground.
    fn plane(&self) -> Result<(usize, [usize; 2], &'static str)> {
        let [a, b, c] = &self.axes;
        for (normal, uv, plane) in [(2, [0, 1], "xy"), (1, [0, 2], "xz"), (0, [1, 2], "yz")] {
            if a[normal].abs() <= norm(*a) * 1e-12
                && b[normal].abs() <= norm(*b) * 1e-12
                && c[uv[0]].abs() <= norm(*c) * 1e-12
                && c[uv[1]].abs() <= norm(*c) * 1e-12
            {
                return Ok((normal, uv, plane));
            }
        }
        Err("oblique extrusion requires a work plane".into())
    }

    /// Rebase an already evaluated group form when PLACEGROUP is reached.
    /// Its own UV axes and signed sweep need not match the placement axes.
    pub(super) fn place(&self, source: &Value) -> Result<Value> {
        let drawn = |key| source.get(key).is_some();
        if drawn("radial") && self != &Self::default() {
            return Err("unsupported transformation of an angular array".into());
        }
        if !drawn("profile_rows")
            && !drawn("transforms")
            && !drawn("axis")
            && !drawn("mesh")
            && let Ok(form) = self.redraw(source)
        {
            return Ok(form);
        }
        let mut form = source.clone();
        self.hold(&mut form)?;
        Ok(form)
    }

    fn redraw(&self, source: &Value) -> Result<Value> {
        let [u, v, w] = match source["plane"].as_str() {
            Some("xy") => [0, 1, 2],
            Some("xz") => [0, 2, 1],
            Some("yz") => [1, 2, 0],
            _ => return Err("unknown group plane".into()),
        };
        let local = Self { axes: [self.axes[u], self.axes[v], self.axes[w]], ..self.clone() };
        let (normal, _, plane) = local.plane()?;
        let mut out = source.clone();
        let k = local.axes[2][normal];
        for (key, other) in [("from", "to"), ("to", "from")] {
            match source[if k < 0. { other } else { key }].as_str() {
                Some(bound) => out[key] = json!(add(&self.at[normal], &scale(bound, k))),
                None if source.get("reach").is_none() => return Err("missing group limit".into()),
                None => {
                    out.as_object_mut().and_then(|form| form.remove(key));
                }
            }
        }
        if k < 0. {
            match source["reach"].as_str() {
                Some("above") => out["reach"] = json!("below"),
                Some("below") => out["reach"] = json!("above"),
                _ => {}
            }
        }
        out["plane"] = json!(plane);
        let point = |p: &mut Value| -> Result<()> {
            let x = p[0].as_str().ok_or("missing group point")?;
            let y = p[1].as_str().ok_or("missing group point")?;
            *p = json!(local.profile(x, y)?);
            Ok(())
        };
        let circle = |c: &mut Value| -> Result<()> {
            point(&mut c["centre"])?;
            c["radius"] = json!(local.radius(c["radius"].as_str().ok_or("missing group radius")?, false)?);
            Ok(())
        };
        if let Some(profile) = out.get_mut("profile").and_then(Value::as_array_mut) {
            for p in profile {
                point(p)?;
            }
        } else if let Some(sketch) = out.get_mut("sketch").and_then(Value::as_array_mut) {
            for edge in sketch {
                if edge.get("radius").is_some() {
                    circle(edge)?;
                } else {
                    point(&mut edge["start"])?;
                    point(&mut edge["end"])?;
                    if let Some(turn) = edge.get_mut("turn") {
                        let sign = local.arc_direction()?;
                        *turn = match (turn.as_f64(), turn.as_str()) {
                            (Some(degrees), _) => json!(degrees * sign),
                            (None, Some(formula)) => json!(scale(formula, sign)),
                            _ => return Err("invalid group arc".into()),
                        };
                    }
                }
            }
        } else if let Some(c) = out.get_mut("circle") {
            circle(c)?;
        } else if source.get("reach").is_none() {
            return Err("unsupported grouped profile".into());
        }
        self.orient(&mut out);
        Ok(out)
    }

    /// A turn about a calculated centre followed by a variable plan rotation can
    /// duplicate both coordinates in both axes. Name the intermediate coordinates
    /// before the second rotation. Every local still fits in one formula.
    pub(super) fn arc_end(&self, shared: &Shared, [x, y]: &[String; 2]) -> Result<[String; 2]> {
        if self.plan.is_some() && shared.on && self.point(&mm(x), &mm(y), "0").iter().any(|v| v.len() > 900) {
            return self.profile(&mm(&shared.keep(x.clone())?), &mm(&shared.keep(y.clone())?));
        }
        self.profile(&mm(x), &mm(y))
    }

    pub(super) fn profile(&self, x: &str, y: &str) -> Result<[String; 2]> {
        let (_, uv, _) = self.plane()?;
        let p = self.point(x, y, "0");
        if self.plan.is_some() {
            for v in &p {
                limited(v.clone())?;
            }
        }
        Ok(uv.map(|i| p[i].clone()))
    }

    /// Circular sketch arcs survive similarities, with the opposite turn
    /// on a mirrored UV plane. A nonuniform scale would give an ellipse.
    pub(super) fn arc_direction(&self) -> Result<f64> {
        self.radius("1", false)?;
        let (_, [u, v], _) = self.plane()?;
        let [x, y, _] = self.axes;
        Ok((x[u] * y[v] - x[v] * y[u]).signum())
    }

    /// The level axes of the plane through `at` along the local directions
    /// `u` and `v`, their Z to the side `w` is on.
    pub(super) fn on_plane(&self, at: [f64; 3], directions: [[f64; 3]; 3]) -> Result<Self> {
        let mut frame = self.clone();
        let [x, y, z] = at.map(|v| (v * 1000.).to_string());
        frame.at = self.point(&x, &y, &z);
        let [u, v, w] = directions.map(|d| std::array::from_fn(|i| (0..3).map(|k| self.axes[k][i] * d[k]).sum::<f64>()));
        let normal = cross(u, v);
        let (length, side) = (norm(normal), dot(normal, w));
        if length <= 1e-12 * norm(u) * norm(v) || side == 0. {
            return Err("degenerate cutting plane".into());
        }
        let x = u.map(|c| c / norm(u));
        let z = normal.map(|c| c / length * side.signum());
        frame.axes = [x, cross(z, x), z];
        frame.workable(false)
    }

    /// Lean the sweep along a local direction, a unit of it as long as one of Z.
    pub(super) fn lean(&mut self, way: [f64; 3]) -> Result<()> {
        let length = norm(way);
        if !(1e-9..=1e9).contains(&length) || way[2].abs() <= 1e-9 * length {
            return Err("invalid cutting direction".into());
        }
        let [x, y, z] = way.map(|c| (c / length).to_string());
        let none = "0".to_owned();
        let one = "1".to_owned();
        let rows = [&one, &none, &x, &none, &none, &one, &y, &none, &none, &none, &z, &none];
        self.transform("xform", &rows.map(String::clone))
    }

    /// A void's `form` between two heights over this plane, either of which it may lack.
    pub(super) fn void(&self, mut form: Value, bounds: [Option<String>; 2]) -> Result<Value> {
        let (normal, _, plane) = self.plane()?;
        let k = self.axes[2][normal];
        let [low, high] = bounds.map(|z| z.map(|z| add(&self.at[normal], &scale(&z, k))));
        let (from, to) = if k < 0. { (high, low) } else { (low, high) };
        form["plane"] = json!(plane);
        form["reach"] = json!(match (&from, &to) {
            (Some(_), None) => "above",
            (None, Some(_)) => "below",
            (None, None) => "through",
            (Some(_), Some(_)) => return Err("unsupported cutting extent".into()),
        });
        for (key, bound) in [("from", from), ("to", to)] {
            if let Some(bound) = bound {
                form[key] = json!(bound);
            }
        }
        self.orient(&mut form);
        Ok(form)
    }

    /// A cone between two radii, millimetres. One of them may be nought.
    pub(super) fn cone(&self, b: &mut Builder, height: &str, [low, high]: [&str; 2]) -> Result<()> {
        let mut profile = vec![["0", "0"]];
        profile.extend((low != "0").then_some([low, "0"]));
        profile.extend((high != "0").then_some([high, height]));
        profile.push(["0", height]);
        let mut form = json!({"plane":"xz","profile":profile,"axis":[["0","0"],["0","1"]],"to":360,"material":b.surface});
        self.hold(&mut form)?;
        b.body(form)
    }

    pub(super) fn extrude(&self, b: &mut Builder, form: Value, height: &str) -> Result<()> {
        let mut form = self.sweep(form, height)?;
        form["material"] = json!(b.surface);
        b.body(form)
    }

    pub(super) fn sweep(&self, mut form: Value, height: &str) -> Result<Value> {
        let (normal, _, plane) = self.plane()?;
        let origin = &self.at[normal];
        let k = self.axes[2][normal];
        let delta = scale(height, k);
        // The extrusion may point backwards even in a right-handed frame.
        // Keep both bounds ordered when a dimension changes sign later.
        let (from, to) = match number(&delta) {
            Ok(d) if d < 0. => (add(origin, &delta), origin.clone()),
            Ok(_) => (origin.clone(), add(origin, &delta)),
            Err(_) => (add(origin, &format!("min(0,{delta})")), add(origin, &format!("max(0,{delta})"))),
        };
        form["plane"] = json!(plane);
        form["from"] = json!(from);
        form["to"] = json!(to);
        self.orient(&mut form);
        Ok(form)
    }

    pub(super) fn cylinder(&self, b: &mut Builder, height: &str, radius: &str) -> Result<()> {
        let frame = self.workable(true)?;
        let circle = json!({"centre":frame.profile("0", "0")?,"radius":frame.radius(radius, false)?});
        frame.extrude(b, json!({"circle":circle,"circle_segments":sides(b)}), height)
    }

    pub(super) fn radius(&self, radius: &str, sphere: bool) -> Result<String> {
        let [x, y, z] = self.axes;
        let k = norm(x);
        let orthogonal = |a: [f64; 3], b: [f64; 3]| a.iter().zip(b).map(|(a, b)| a * b).sum::<f64>().abs() < 1e-10 * k * k;
        if (norm(y) - k).abs() > 1e-10 * k
            || !orthogonal(x, y)
            || sphere && ((norm(z) - k).abs() > 1e-10 * k || !orthogonal(x, z) || !orthogonal(y, z))
        {
            return Err("elliptic scaling".into());
        }
        Ok(scale(radius, k))
    }

    pub(super) fn angles(&self, start: &str, end: &str) -> [String; 2] {
        let [x, y, _] = self.axes;
        let offset = x[1].atan2(x[0]).to_degrees().to_string();
        if x[0] * y[1] < x[1] * y[0] {
            [add(&offset, &scale(end, -1.)), add(&offset, &scale(start, -1.))]
        } else {
            [add(&offset, start), add(&offset, end)]
        }
    }
}

fn norm(v: [f64; 3]) -> f64 {
    v[0].hypot(v[1]).hypot(v[2])
}

#[test]
fn opening_master_inclined_cuts_keep_their_basis_across_unit_roundoff() {
    for sign in [-1., 1.] {
        let basis = |length: f64| {
            let mut frame = Frame::default();
            frame.axes[2] = [sign * 0.6 * length, 0., 0.8 * length];
            let work = frame.workable(false).unwrap();
            assert_eq!(work.transforms.len(), 3);
            norm(work.axes[0])
        };
        let base = basis(1.);
        assert!((base - basis(1. - f64::EPSILON)).abs() < 1e-13);
        assert!((base - basis(1. + f64::EPSILON)).abs() < 1e-13);
        assert!((base - basis(1.2)).abs() > 1e-3);
    }
}
