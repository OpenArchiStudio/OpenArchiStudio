//! Affine placement of one form in its object's local axes. Each step turns
//! or scales about a pivot, and formulas may drive the pivot and the amount.

use super::*;
use openarchistudio_oas::transform::Axis;

/// Steps one form may have.
pub const MAX_TRANSFORMS: usize = 32;

/// One step in the object's own axes. A pivot and a distance are in
/// millimetres, an angle in degrees, right-handed about its axis.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Transform {
    Move([Expr; 3]),
    Turn {
        axis: P3,
        origin: [Expr; 3],
        degrees: Expr,
    },
    /// Stretched `by` along `axis` alone, from the plane through `origin`.
    Scale {
        axis: P3,
        origin: [Expr; 3],
        by: Expr,
    },
}

impl Transform {
    pub(super) fn exprs(&self) -> impl Iterator<Item = &Expr> {
        let (point, amount) = match self {
            Self::Move(by) => (by, None),
            Self::Turn { origin, degrees: v, .. } | Self::Scale { origin, by: v, .. } => (origin, Some(v)),
        };
        point.iter().chain(amount)
    }

    pub(super) fn exprs_mut(&mut self) -> impl Iterator<Item = &mut Expr> {
        let (point, amount) = match self {
            Self::Move(by) => (by, None),
            Self::Turn { origin, degrees: v, .. } | Self::Scale { origin, by: v, .. } => (origin, Some(v)),
        };
        point.iter_mut().chain(amount)
    }

    /// `map` followed by this step.
    pub(super) fn after<'a>(&'a self, map: Frame, mut num: impl FnMut(&'a Expr) -> Result<f64, String>) -> Result<Frame, String> {
        let mut point = |[x, y, z]: &'a [Expr; 3]| -> Result<P3, String> { Ok([num(x)?, num(y)?, num(z)?]) };
        let next = match self {
            Self::Move(by) => Frame { origin: add(map.origin, point(by)?), ..map },
            Self::Turn { axis, origin, degrees } => {
                let (axis, at) = (Axis::new(*axis)?, point(origin)?);
                map.about(at, axis.turn(num(degrees)?))
            }
            Self::Scale { axis, origin, by } => {
                let (axis, at, k) = (Axis::new(*axis)?, point(origin)?, num(by)?);
                map.about(at, axis.scale(k)?)
            }
        };
        if next.origin.iter().any(|v| !v.is_finite() || v.abs() > MAX_COORD) {
            return Err("a transform moves the form outside coordinate limits".into());
        }
        Ok(next)
    }
}

impl Form {
    /// Where its transforms put the object's own axes, none without any. The
    /// last step acts first, so a nested step follows the ones around it.
    pub(super) fn placement<'a>(&'a self, mut num: impl FnMut(&'a Expr) -> Result<f64, String>) -> Result<Option<Frame>, String> {
        if self.transforms.is_empty() {
            return Ok(None);
        }
        self.transforms.iter().rev().try_fold(Frame::LEVEL, |map, step| step.after(map, &mut num)).map(Some)
    }

    pub(super) fn check_transforms(&self) -> Result<(), String> {
        if self.transforms.is_empty() {
            return Ok(());
        }
        if self.transforms.len() > MAX_TRANSFORMS {
            return Err(format!("it has {} transforms, more than {MAX_TRANSFORMS}", self.transforms.len()));
        }
        self.transforms.iter().try_for_each(|step| match step {
            Transform::Move(_) => Ok(()),
            Transform::Turn { axis, .. } | Transform::Scale { axis, .. } => Axis::new(*axis).map(|_| ()),
        })
    }
}

/// Whether every corner is still a coordinate a project may hold.
pub(super) fn within(tris: &[[P3; 3]]) -> Result<(), String> {
    if tris.iter().flatten().flatten().any(|v| !v.is_finite() || v.abs() > MAX_COORD) {
        return Err("a transformed corner lies outside coordinate limits".into());
    }
    Ok(())
}

impl Frame {
    /// These axes after a linear map about `at`.
    fn about(self, at: P3, linear: impl Fn(P3) -> P3) -> Frame {
        Frame { origin: add(at, linear(crate::view3d::sub(self.origin, at))), x: linear(self.x), y: linear(self.y), z: linear(self.z) }
    }

    /// `inner`, drawn in these axes, in the axes these are drawn in.
    pub(super) fn holding(&self, inner: Frame) -> Frame {
        let linear = |v: P3| std::array::from_fn(|k| self.x[k] * v[0] + self.y[k] * v[1] + self.z[k] * v[2]);
        Frame { origin: self.map(inner.origin), x: linear(inner.x), y: linear(inner.y), z: linear(inner.z) }
    }

    /// Point `p` of these axes in the axes these are drawn in.
    pub(super) fn map(&self, p: P3) -> P3 {
        self.point(P2(p[0], p[1]), p[2])
    }

    /// Whether a circle on it swept along its normal is a right cylinder.
    pub(super) fn keeps_circles(&self) -> bool {
        let square = |a: P3, b: P3| dot(a, b).powi(2) <= 1e-18 * dot(a, a) * dot(b, b);
        (dot(self.x, self.x) - dot(self.y, self.y)).abs() <= 1e-9 * dot(self.x, self.x)
            && square(self.x, self.y)
            && square(self.x, self.z)
            && square(self.y, self.z)
    }

    /// Move a finished solid drawn in these axes, keeping its faces turned out.
    pub(super) fn place(&self, piece: &mut Piece) -> Result<(), String> {
        let mirrored = !self.right_handed();
        for face in &mut piece.tris {
            for p in face.iter_mut() {
                *p = self.map(*p);
            }
            if mirrored {
                face.swap(1, 2);
            }
        }
        within(&piece.tris)?;
        (piece.bottom, piece.top) = heights(&piece.tris);
        // An upright solid is still seen as its own outline from above.
        let upright = [self.x[2], self.y[2], self.z[0], self.z[1]].iter().all(|v| v.abs() < 1e-12);
        if upright {
            for ring in std::iter::once(&mut piece.outline).chain(&mut piece.holes) {
                for p in ring.iter_mut() {
                    let q = self.point(*p, 0.);
                    *p = P2(q[0], q[1]);
                }
                if mirrored != (self.z[2] < 0.) {
                    ring.reverse();
                }
            }
        } else {
            piece.outline = crate::geom::hull(piece.tris.iter().flatten().map(|p| P2(p[0], p[1])).collect());
            piece.holes.clear();
        }
        piece.round &= self.keeps_circles();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn object(form: serde_json::Value) -> ObjectDefinition {
        serde_json::from_value(json!({"types":{"Base":{}},"parameters":[{"name":"W","instance":true,"value":800},{"name":"T","kind":"angle","instance":true,"value":0}], "forms":[form]})).unwrap()
    }

    fn built(f: &ObjectDefinition, sizes: serde_json::Value) -> Piece {
        let sizes = serde_json::from_value(sizes).unwrap();
        let values = f.values("Base", &sizes).unwrap();
        let [piece] = f.pieces(&values).unwrap().try_into().ok().unwrap();
        if let Some([lo, hi]) = f.conservative_bounds(&values) {
            assert!(piece.tris.iter().flatten().all(|p| (0..3).all(|i| lo[i] <= p[i] && p[i] <= hi[i])));
        }
        piece
    }

    fn volume(p: &Piece) -> f64 {
        p.tris.iter().map(|[a, b, c]| dot(*a, cross(*b, *c))).sum::<f64>() / 6.
    }

    fn reach(p: &Piece, k: usize) -> [f64; 2] {
        p.tris.iter().flatten().fold([f64::INFINITY, f64::NEG_INFINITY], |[a, b], q| [a.min(q[k]), b.max(q[k])])
    }

    fn near(a: [f64; 2], b: [f64; 2]) {
        assert!((a[0] - b[0]).abs() < 1e-6 && (a[1] - b[1]).abs() < 1e-6, "{a:?} is not {b:?}");
    }

    /// Every shape of form, scaled along one axis and turned, keeps outward faces and the volume the scale implies.
    #[test]
    fn a_scale_about_a_pivot_applies_to_every_kind_of_form() {
        let square = json!([{"start":[0,0],"end":[400,0]},{"start":[400,0],"end":[400,200]},{"start":[400,200],"end":[0,200]},{"start":[0,200],"end":[0,0]}]);
        let small = json!([{"start":[100,50],"end":[300,50]},{"start":[300,50],"end":[300,150]},{"start":[300,150],"end":[100,150]},{"start":[100,150],"end":[100,50]}]);
        let prism = object(json!({"sketch":square,"to":300}));
        let tris: Vec<[P3; 3]> = built(&prism, json!({})).tris;
        for form in [
            json!({"sketch":square,"to":300}),
            json!({"circle":{"centre":[200,100],"radius":100},"to":300}),
            json!({"sketch":square,"top":small,"to":300}),
            json!({"plane":"xz","profile":[[0,0],[300,0],[300,200],[0,200]],"axis":[[0,0],[0,1]],"to":360}),
            json!({"sketch":[{"start":[0,0],"end":[500,0]}],"sweep":{"profile":[{"start":[-20,-20],"end":[20,-20]},{"start":[20,-20],"end":[20,20]},{"start":[20,20],"end":[-20,20]},{"start":[-20,20],"end":[-20,-20]}]}}),
            json!({"mesh":tris}),
        ] {
            let plain = built(&object(form.clone()), json!({}));
            let mut scaled = form.clone();
            scaled["transforms"] = json!([
                {"turn":{"axis":[0,0,1],"origin":[10,20,0],"degrees":"T"}},
                {"scale":{"axis":[1,0,0],"origin":["W / 8",0,0],"by":"W / 400"}}, {"move":[0,"W",5]}, {"move":[0,"0 - W",-5]}]);
            let object = object(scaled);
            object.check(&|_| true).unwrap();
            for (sizes, k) in [(json!({"W":400}), 1.), (json!({}), 2.), (json!({"W":-1200,"T":30}), -3.0_f64)] {
                let piece = built(&object, sizes);
                assert!(volume(&piece) > 0., "{form}");
                assert!((volume(&piece) / volume(&plain) - k.abs()).abs() < 1e-9, "{form}");
            }
            let [lo, hi] = reach(&plain, 0);
            near(reach(&built(&object, json!({})), 0), [100. + 2. * (lo - 100.), 100. + 2. * (hi - 100.)]);
            near(reach(&built(&object, json!({})), 1), reach(&plain, 1));
        }
    }

    #[test]
    fn a_nested_step_follows_the_axes_around_it() {
        // Stretched along its own x, then turned upright about y.
        let f = object(json!({"profile":[[0,0],[100,0],[100,50],[0,50]],"to":20,"transforms":[
            {"turn":{"axis":[0,2,0],"origin":[0,0,0],"degrees":-90}},{"scale":{"axis":[1,0,0],"origin":[0,0,0],"by":"W / 100"}}]}));
        let piece = built(&f, json!({}));
        near(reach(&piece, 2), [0., 800.]);
        near(reach(&piece, 0), [-20., 0.]);
        // The same steps the other way round stretch the turned thickness.
        let mut other = f.clone();
        other.forms[0].transforms.reverse();
        let piece = built(&other, json!({}));
        near(reach(&piece, 2), [0., 100.]);
        near(reach(&piece, 0), [-160., 0.]);
    }

    #[test]
    fn a_stretched_circle_is_no_longer_round_and_mirrors_keep_its_outline() {
        let ring = |w: f64| {
            let f = object(
                json!({"circle":{"centre":[0,0],"radius":100},"to":50,"transforms":[{"scale":{"axis":[1,0,0],"origin":[0,0,0],"by":"W / 400"}}]}),
            );
            built(&f, json!({"W":w}))
        };
        assert!(ring(400.).round && ring(-400.).round && !ring(800.).round);
        for w in [400., 800., -800.] {
            assert!(crate::geom::area(&ring(w).outline) > 0.);
        }
    }

    #[test]
    fn a_void_that_cuts_the_wall_is_turned_and_scaled_too() {
        let hole = |steps: serde_json::Value| -> ObjectDefinition {
            serde_json::from_value(json!({"category":"window","types":{"Base":{}},
                "parameters":[{"name":"Width","value":800},{"name":"Height","value":1000},{"name":"T","kind":"angle","instance":true,"value":0}],
                "forms":[{"void":true,"cuts":"host","plane":"xz","profile":[[-400,0],[400,0],[400,1000],[-400,1000]],
                    "from":"-Wall Thickness / 2 - 2","to":"Wall Thickness / 2 + 2","transforms":steps}]}))
            .unwrap()
        };
        let cut = |f: &ObjectDefinition, sizes: serde_json::Value| {
            f.check(&|_| true).unwrap();
            let values = f.values("Base", &serde_json::from_value(sizes).unwrap()).unwrap();
            let [void] = f.host_voids(&values).unwrap().try_into().ok().unwrap();
            (Shape::of(0, true, &void).unwrap(), f.host_void_area(&values))
        };
        let (scaled, area) = cut(&hole(json!([{"scale":{"axis":[0,0,1],"origin":[0,0,0],"by":1.5}}])), json!({}));
        assert!((scaled.max[2] - 1500.).abs() < 1e-6 && (area.unwrap() - 800. * 1500.).abs() < 1.);
        // Stretched through the wall it takes as much of its face.
        let (deep, area) = cut(&hole(json!([{"scale":{"axis":[0,1,0],"origin":[0,0,0],"by":2}}])), json!({}));
        assert!((deep.max[1] - 204.).abs() < 1e-6 && (area.unwrap() - 800. * 1000.).abs() < 1.);
        // A tilted one leaves no single area, and its angle may be a formula.
        let turned = hole(json!([{"turn":{"axis":[1,0,0],"origin":[0,0,0],"degrees":"T"}}]));
        assert!(cut(&turned, json!({})).1.is_some());
        let (tilted, area) = cut(&turned, json!({"T":30}));
        assert!((tilted.max[1] - 102. * 30f64.to_radians().cos()).abs() < 1e-6 && area.is_none(), "{:?}", tilted.max);
    }

    #[test]
    fn a_transform_says_one_thing_and_stays_in_range() {
        let base = json!({"profile":[[0,0],[100,0],[100,50],[0,50]],"to":20});
        let check = |steps: serde_json::Value, void: bool| {
            let mut form = base.clone();
            form["transforms"] = steps;
            form["void"] = json!(void);
            let f: ObjectDefinition = serde_json::from_value(json!({"types":{"Base":{}},"forms":[form]})).map_err(|e| e.to_string())?;
            f.check(&|_| true)?;
            f.pieces(&f.values("Base", &Default::default())?).map(|_| ())
        };
        let step = |by: serde_json::Value| json!({"scale":{"axis":[1,0,0],"origin":[0,0,0],"by":by}});
        assert!(check(json!([step(json!(2))]), false).is_ok());
        for bad in [
            json!([{"scale":{"axis":[1,0,0],"origin":[0,0,0]}}]),
            json!([{"turn":{"axis":[1,0,0],"origin":[0,0,0],"by":2}}]),
            json!([{"turn":{"axis":[0,0,0],"origin":[0,0,0],"degrees":2}}]),
            json!([step(json!(0))]),
            json!([step(json!(1e9))]),
            json!([{"move":[1e12,0,0]}]),
            json!(vec![step(json!(2)); MAX_TRANSFORMS + 1]),
        ] {
            assert!(check(bad.clone(), false).is_err(), "{bad}");
        }
        assert!(check(json!([step(json!(2))]), true).is_ok());
    }
}
