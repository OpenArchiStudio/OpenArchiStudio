//! A fixed opening can draw a row one piece at a time. Its parameter
//! script may turn that row into one array with a live count and pitch.
//! Compare the actual copies at the placed settings, in drawing order.
use super::{Builder, Found, host};
use crate::Part;
use openarchistudio_oas::formula::eval;
use openarchistudio_oas::transform::Axis;
use serde_json::Value;
use std::collections::BTreeMap;

struct At(BTreeMap<String, f64>);

impl At {
    fn placement(part: &Part, found: &Found) -> Option<Self> {
        let b = &found.builder;
        let mut at = Self(BTreeMap::new());
        for field in b.data["parameters"].as_array()? {
            let value = &field["value"];
            if let Some(value) = value.as_f64().or_else(|| value.as_bool().map(f64::from)) {
                at.0.insert(field["name"].as_str()?.into(), value);
            }
        }
        let [(_, thickness), (_, reveal)] = host::told(part);
        at.0.insert("Wall Thickness".into(), thickness);
        at.0.insert(host::REVEAL.into(), reveal);
        let face = at.eval(&host::face(part, &found.attempt.depth))?;
        at.0.insert(host::FACE.into(), face);
        // Locals are topologically ordered. Leave an unavailable result
        // absent. A guard may skip it, but a live read will fail the proof.
        for (name, formula) in b.shared.list.borrow().iter() {
            if let Some(x) = at.eval(formula) {
                at.0.insert(name.clone(), x);
            }
        }
        Some(at)
    }

    fn eval(&self, formula: &str) -> Option<f64> {
        eval(formula, &mut |key| self.0.get(key).copied().ok_or_else(String::new)).ok()
    }

    fn number(&self, value: &Value) -> Option<f64> {
        value.as_f64().or_else(|| self.eval(value.as_str()?))
    }

    fn xyz(&self, point: &Value) -> Option<[f64; 3]> {
        let [x, y, z] = items(point) else { return None };
        Some([self.number(x)?, self.number(y)?, self.number(z)?])
    }

    /// A fixed loop may have turned its vertices directly, while a live
    /// member uses several nested frames. Resolve the same points in object
    /// space, retaining their order and all non-geometric properties.
    fn placed_points(&self, item: &mut Value, plane: Option<[usize; 3]>, copy: Option<&Value>) -> Option<()> {
        let field = if plane.is_some() { "profile" } else { "points" };
        let source = item[field].as_array()?;
        if plane.is_some() && !(3..=1000).contains(&source.len()) || plane.is_none() && source.len() != 4 {
            return None;
        }
        let mut points = Vec::with_capacity(source.len());
        for value in source {
            let point = if let Some([u, v, _]) = plane {
                let [x, y] = items(value) else { return None };
                let mut p = [0.; 3];
                p[u] = self.number(x)?;
                p[v] = self.number(y)?;
                p
            } else {
                self.xyz(value)?
            };
            points.push(point);
        }
        let steps = match item.get("transforms") {
            None => &[][..],
            Some(v) => v.as_array()?.as_slice(),
        };
        if steps.len() > 32 {
            return None;
        }
        for step in steps.iter().rev().chain(copy) {
            if step.as_object()?.len() != 1 {
                return None;
            }
            if let Some(by) = step.get("move") {
                if plane.is_some() {
                    return None;
                }
                let by = self.xyz(by)?;
                for p in &mut points {
                    *p = std::array::from_fn(|i| p[i] + by[i]);
                }
                continue;
            }
            let turn = step.get("turn");
            let op = turn.or_else(|| step.get("scale"))?;
            let axis = self.xyz(&op["axis"])?;
            // Only a turn normal to the profile preserves both extrusion
            // depths. A texture has its own independent three-dimensional frame.
            if let Some([u, v, _]) = plane
                && (turn.is_none() || axis[u] != 0. || axis[v] != 0.)
            {
                return None;
            }
            let axis = Axis::new(axis).ok()?;
            let at = self.xyz(&op["origin"])?;
            let mut apply = |linear: &dyn Fn([f64; 3]) -> [f64; 3]| {
                for p in &mut points {
                    let delta = linear(std::array::from_fn(|i| p[i] - at[i]));
                    *p = std::array::from_fn(|i| delta[i] + at[i]);
                }
            };
            if turn.is_some() {
                apply(&axis.turn(self.number(&op["degrees"])?));
            } else {
                apply(&axis.scale(self.number(&op["by"])?).ok()?);
            }
        }
        if points.iter().flatten().any(|x| !x.is_finite()) {
            return None;
        }
        item.as_object_mut()?.remove("transforms");
        item[field] = serde_json::json!(points);
        Some(())
    }

    /// Compare a variable outline with the script's original points at
    /// placement. Only the repeated points change. The remainder of the
    /// form, including its material, projection and cuts, is compared whole.
    fn profile(&self, form: &Value) -> Option<Value> {
        let mut expanded = form.clone();
        let rows = expanded.as_object_mut()?.remove("profile_rows")?;
        let seed = form["profile"].as_array()?;
        let mut result = Vec::new();
        let mut start = 0;
        for row in rows.as_array()? {
            let first = usize::try_from(row["first"].as_u64()?).ok()?;
            let points = usize::try_from(row["points"].as_u64()?).ok()?;
            let count = self.number(&row["count"])?;
            if points == 0 || count.fract() != 0. || !(0. ..=256.).contains(&count) {
                return None;
            }
            result.extend_from_slice(seed.get(start..first)?);
            start = first.checked_add(points)?;
            let chunk = seed.get(first..start)?;
            if result.len() + chunk.len() * count as usize > 1000 {
                return None;
            }
            let step = &row["step"];
            let (origin, step_angle, shift) = if let Some([x, y]) = step.get("shift").map(items) {
                ([0.; 2], 0., [self.number(x)?, self.number(y)?])
            } else {
                let turn = &step["turn"];
                let [x, y] = items(&turn["centre"]) else { return None };
                ([self.number(x)?, self.number(y)?], self.number(&turn["degrees"])?.to_radians(), [0.; 2])
            };
            for i in 0..count as usize {
                let n = i as f64;
                let (s, c) = (n * step_angle).sin_cos();
                for point in chunk {
                    let [x, y] = items(point) else { return None };
                    let (x, y) = (self.number(x)? - origin[0], self.number(y)? - origin[1]);
                    result.push(serde_json::json!([origin[0] + c * x - s * y + n * shift[0], origin[1] + s * x + c * y + n * shift[1]]));
                }
            }
        }
        result.extend_from_slice(seed.get(start..)?);
        if !(3..=1000).contains(&result.len()) {
            return None;
        }
        expanded["profile"] = Value::Array(result);
        Some(expanded)
    }

    /// The native array enumerates a Cartesian product in declaration
    /// order, the first axis varying fastest. Check one position at a
    /// time, never expanding past the original drawing's remaining forms.
    fn grid(&self, rows: &Value, remaining: usize) -> Option<impl Iterator<Item = [f64; 3]>> {
        let rows = items(rows);
        if !(1..=3).contains(&rows.len()) {
            return None;
        }
        let mut axes = [(1usize, [0.; 3]); 3];
        let mut total = 1;
        for (row, axis) in rows.iter().zip(&mut axes) {
            let [n, x, y, z] = items(row) else { return None };
            let count = self.number(n)?;
            if !(1. ..=256.).contains(&count) || count.fract() != 0. {
                return None;
            }
            // The spacing of an axis with only its seed is never read.
            if count == 1. {
                continue;
            }
            let step = [self.number(x)?, self.number(y)?, self.number(z)?];
            total *= count as usize;
            if total > remaining || step.iter().all(|v| v.abs() < 1e-8) {
                return None;
            }
            *axis = (count as usize, step);
        }
        Some((0..total).map(move |mut index| {
            let mut delta = [0.; 3];
            for (count, step) in axes {
                let position = (index % count) as f64;
                index /= count;
                for (value, by) in delta.iter_mut().zip(step) {
                    *value += position * by;
                }
            }
            delta
        }))
    }

    /// Follow the chosen material through local aliases. The same
    /// active source parameter must carry the same attribute in both
    /// drawings. Numeric results cannot stand in for attribute names.
    fn attribute(&self, b: &Builder, text: &str) -> Option<String> {
        use openarchistudio_oas::formula::{Node, parse, selected};
        let mut key = text.to_owned();
        for _ in 0..64 {
            if b.named.contains_key(&key) {
                return Some(key);
            }
            let source = b.shared.formula(&key)?;
            let tree = parse(&source).ok()?;
            let Node::Name(name) = selected(&source, &tree, &mut |k| self.0.get(k).copied().ok_or_else(String::new)).ok()? else {
                return None;
            };
            key.clone_from(name);
        }
        None
    }

    /// Resolve a guard before its array or contour. A conditional
    /// projection can leave a visible form with its ordinary mapping.
    /// Preserve all the coordinates of every active map.
    fn active<'a>(&self, forms: &'a [Value]) -> Option<Vec<std::borrow::Cow<'a, Value>>> {
        let mut active = Vec::new();
        for form in forms {
            let mut item = std::borrow::Cow::Borrowed(form);
            if let Some(test) = form.get("visible") {
                if self.number(test)? == 0. {
                    continue;
                }
                item.to_mut().as_object_mut()?.remove("visible");
            }
            if let Some(test) = form.get("texture_map").and_then(|map| map.get("enabled")) {
                if self.number(test)? == 0. {
                    item.to_mut().as_object_mut()?.remove("texture_map");
                } else {
                    item.to_mut()["texture_map"].as_object_mut()?.remove("enabled");
                }
            }
            active.push(item);
        }
        Some(active)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Proof {
    Complete,
    NeedsProjections,
    NeedsReference,
}

struct Compare<'a> {
    old: At,
    new: At,
    drafts: [&'a Builder; 2],
}

fn items(value: &Value) -> &[Value] {
    value.as_array().map_or(&[], Vec::as_slice)
}

impl<'a> Compare<'a> {
    /// Compare the same placement. A common control must keep its value,
    /// even if rounding a count or selecting a finish hides the change.
    /// Additional inputs may have been constants in the first drawing.
    fn placed(part: &Part, before: &'a Found, after: &'a Found) -> Option<Self> {
        let old = At::placement(part, before)?;
        let new = At::placement(part, after)?;
        for p in items(&before.builder.data["parameters"]) {
            let key = p["name"].as_str()?;
            if old.0.get(key).zip(new.0.get(key)).is_some_and(|(x, y)| x != y) {
                return None;
            }
        }
        Some(Self { old, new, drafts: [&before.builder, &after.builder] })
    }

    fn same_bindings(&self, text: &str) -> bool {
        let [a, b] = self.drafts;
        !text.contains(['[', ']'])
            && (!text.contains("Wall Thickness") || self.old.0.get("Wall Thickness") == self.new.0.get("Wall Thickness"))
            && crate::convert::words(text).all(|key| {
                self.old.0.get(key) == self.new.0.get(key)
                    && a.named.get(key) == b.named.get(key)
                    && a.lettering.inputs.get(key) == b.lettering.inputs.get(key)
            })
    }

    /// A named attribute such as a line style is not a number. The same
    /// selector may receive different local names in the two drawings.
    fn same_attribute(&self, x: &str, y: &str) -> bool {
        let [a, b] = self.drafts;
        if let Some(key) = self.old.attribute(a, x)
            && self.new.attribute(b, y).as_ref() == Some(&key)
            && self.same_bindings(&key)
        {
            return true;
        }
        let (Some(left), Some(right)) = (a.shared.formula(x), b.shared.formula(y)) else { return false };
        if left != right || left.contains("Value_") {
            return false;
        }
        crate::convert::words(&left).any(|key| a.named.contains_key(key)) && self.same_bindings(&left)
    }

    fn shifted(&self, a: &Value, b: &Value, by: f64) -> bool {
        self.old.number(a).zip(self.new.number(b)).is_some_and(|(x, y)| (x - (y + by)).abs() < 1e-6)
    }

    fn point(&self, a: &Value, b: &Value, by: &[f64]) -> bool {
        items(a).len() == by.len() && items(b).len() == by.len() && by.iter().enumerate().all(|(i, &d)| self.shifted(&a[i], &b[i], d))
    }

    fn same(&self, a: &Value, b: &Value) -> bool {
        match (a, b) {
            (Value::Object(a), Value::Object(b)) => {
                a.len() == b.len() && a.iter().all(|(key, v)| b.get(key).is_some_and(|w| self.same(v, w)))
            }
            (Value::Array(a), Value::Array(b)) => a.len() == b.len() && a.iter().zip(b).all(|(v, w)| self.same(v, w)),
            // Local names belong to separate drafts, even if they look alike.
            (Value::String(x), Value::String(y)) if x == y && !x.contains("Value_") => self.same_bindings(x),
            (Value::String(x), Value::String(y)) if self.same_attribute(x, y) => true,
            _ if a.is_string() || a.is_number() => self.shifted(a, b, 0.),
            _ => a == b,
        }
    }

    /// A variable extrusion can become a surface at zero thickness.
    /// The extra flag has no effect on a solid, including each translated
    /// copy of a row. Check both placed depths before ignoring that key.
    fn allows_surface(&self, old: &Value, new: &Value) -> bool {
        let solid =
            |at: &At, form: &Value| at.number(&form["from"]).zip(at.number(&form["to"])).is_some_and(|(lo, hi)| (hi - lo).abs() > 1e-6);
        old.get("allow_surface").is_none() && new["allow_surface"] == true && solid(&self.old, old) && solid(&self.new, new)
    }

    fn same_solid(&self, x: &Value, y: &Value) -> bool {
        if x.get("profile_rows").is_none() && y.get("profile_rows").is_some() {
            let Some(expanded) = self.new.profile(y) else {
                return false;
            };
            return self.same_solid(x, &expanded);
        }
        if self.allows_surface(x, y) {
            let mut old = x.clone();
            old["allow_surface"] = Value::Bool(true);
            self.same(&old, y)
        } else {
            self.same(x, y)
        }
    }

    /// A moving intersection may add copies belonging only to other
    /// size intervals. Require all active marks in their original order.
    /// The two drafts need not use the same local names for their guards.
    fn ordered(&self, before: &Value, after: &Value, compare: fn(&Self, &Value, &Value) -> bool) -> bool {
        let (Some(before), Some(after)) = (before.as_array(), after.as_array()) else { return false };
        let (Some(a), Some(b)) = (self.old.active(before), self.new.active(after)) else { return false };
        a.len() == b.len() && a.iter().zip(&b).all(|(a, b)| compare(self, a, b))
    }

    /// A translated shape has the same axes and angles, with every pivot
    /// translated with it. For a texture, the move places the map's origin.
    /// Earlier steps in that frame (stored last) do not move at all.
    fn transforms(&self, a: &Value, b: &Value, by: &[f64; 3], mut texture: bool) -> bool {
        let (a, b) = (items(a), items(b));
        if a.len() != b.len() {
            return false;
        }
        let mut local = false;
        for (x, y) in a.iter().zip(b) {
            if texture && x.get("move").is_some() {
                if !self.point(&x["move"], &y["move"], by) {
                    return false;
                }
                texture = false;
                local = true;
            } else if local || x.get("move").is_some() {
                if !self.same(x, y) {
                    return false;
                }
            } else {
                let (op, amount) = if x.get("turn").is_some() { ("turn", "degrees") } else { ("scale", "by") };
                let (x, y) = (&x[op], &y[op]);
                if x["axis"] != y["axis"] || !self.same(&x[amount], &y[amount]) || !self.point(&x["origin"], &y["origin"], by) {
                    return false;
                }
            }
        }
        !texture
    }

    fn texture(&self, a: &Value, b: &Value, by: &[f64; 3]) -> bool {
        let (Some(a), Some(b)) = (a.as_object(), b.as_object()) else { return false };
        // The entire row may receive its axes only after NEXT. Each
        // original projection must then match the same unshifted frame.
        if matches!(b.get("shared"), Some(Value::Bool(true))) {
            return a.len() + 1 == b.len()
                && !a.contains_key("shared")
                && a.contains_key("projection")
                && a.iter().all(|(key, v)| b.get(key).is_some_and(|w| self.same(v, w)));
        }
        a.len() == b.len()
            && a.contains_key("transforms")
            && a.iter().all(|(key, v)| {
                b.get(key).is_some_and(|w| if key == "transforms" { self.transforms(v, w, by, true) } else { self.same(v, w) })
            })
    }

    fn form(&self, old: &Value, new: &Value, offset: Option<[f64; 3]>) -> bool {
        let (Some(a), Some(b)) = (old.as_object(), new.as_object()) else { return false };
        if a.len() + usize::from(b.contains_key("repeat")) + usize::from(self.allows_surface(old, new)) != b.len() {
            return false;
        }
        a.iter().all(|(key, v)| {
            let Some(w) = b.get(key) else { return false };
            let Some(by) = offset else { return self.same(v, w) };
            let [u, v_axis, normal] = match old["plane"].as_str() {
                Some("xy") => [0, 1, 2],
                Some("xz") => [0, 2, 1],
                Some("yz") => [1, 2, 0],
                _ => return false,
            };
            match key.as_str() {
                "profile" => {
                    items(v).len() >= 3
                        && items(v).len() == items(w).len()
                        && items(v).iter().zip(items(w)).all(|(p, q)| self.point(p, q, &[by[u], by[v_axis]]))
                }
                "from" | "to" => self.shifted(v, w, by[normal]),
                "transforms" => self.transforms(v, w, &by, false),
                "texture_map" => self.texture(v, w, &by),
                "material" => self.same(v, w),
                "plane" | "allow_surface" | "no_volume" | "group" => v == w,
                _ => false,
            }
        })
    }

    /// Compare the corners and projection of each member at its original
    /// position. The array step acts after the seed's own transforms.
    fn turned(&self, old: &Value, seed: &Value, step: &Value, index: usize) -> Option<()> {
        let mut original = old.clone();
        let mut member = seed.clone();
        member.as_object_mut()?.remove("radial")?;
        let mut rotation = step.clone();
        let degrees = self.new.number(&step["turn"]["degrees"])?;
        let turns = degrees.rem_euclid(360.) * index as f64 / 360.;
        if !turns.is_finite() || index > 0 && (turns - turns.round()).abs() < 1e-12 {
            return None;
        }
        rotation["turn"]["degrees"] = serde_json::json!(turns * 360.);
        let copy = (index != 0).then_some(&rotation);
        if let Some(map) = member.get_mut("texture_map")
            && map.get("projection").is_some()
        {
            let previous = original.get_mut("texture_map")?;
            let shared = map["shared"] == true;
            if shared && previous.get("shared").is_none() {
                map.as_object_mut()?.remove("shared");
            }
            self.old.placed_points(previous, None, None)?;
            self.new.placed_points(map, None, if shared { None } else { copy })?;
        }
        let plane = match seed["plane"].as_str().unwrap_or("xy") {
            "xy" => [0, 1, 2],
            "xz" => [0, 2, 1],
            "yz" => [1, 2, 0],
            _ => return None,
        };
        let simple = |f: &Value| {
            f.as_object().is_some_and(|obj| {
                obj.contains_key("profile")
                    && obj.keys().all(|key| {
                        matches!(
                            key.as_str(),
                            "plane"
                                | "profile"
                                | "from"
                                | "to"
                                | "transforms"
                                | "texture_map"
                                | "material"
                                | "allow_surface"
                                | "no_volume"
                                | "group"
                        )
                    })
            })
        };
        if simple(&original) && simple(&member) {
            self.old.placed_points(&mut original, Some(plane), None)?;
            self.new.placed_points(&mut member, Some(plane), copy)?;
        } else if index != 0 {
            // Other shapes have additional geometry. Require the exact
            // sequence of transforms rather than moving just their profile.
            let steps = member.as_object_mut()?.entry("transforms").or_insert_with(|| serde_json::json!([])).as_array_mut()?;
            if steps.len() + index > 32 {
                return None;
            }
            steps.splice(..0, std::iter::repeat_n(step.clone(), index));
        }
        self.same_solid(&original, &member).then_some(())
    }

    fn solids(&self, before: &Value, after: &Value) -> Option<()> {
        let old = self.old.active(before.as_array()?)?;
        let mut prior = old.iter();
        for form in self.new.active(after.as_array()?)? {
            if let Some(radial) = form.get("radial")
                && prior.as_slice().first()?.get("radial").is_none()
            {
                let count = self.new.number(&radial["count"])?;
                if count.fract() != 0. || !(1. ..=256.).contains(&count) || count as usize > prior.len() {
                    return None;
                }
                for index in 0..count as usize {
                    self.turned(prior.next()?, &form, &radial["step"], index)?;
                }
            } else {
                self.same_solid(prior.next()?, &form).then_some(())?;
            }
        }
        prior.next().is_none().then_some(())
    }

    fn covers(&self, old: &[Value], new: &[Value]) -> Option<Proof> {
        let mut proof = Proof::Complete;
        let mut check = |old: &Value, new: &Value, offset| {
            if self.form(old, new, offset) {
                return Some(());
            }
            // If the only difference is an absent mapping, request a
            // complete projection pass. It must restore these exact axes.
            if old.get("texture_map").is_none() {
                let mut plain = new.clone();
                plain.as_object_mut()?.remove("texture_map")?;
                self.form(old, &plain, offset).then_some(())?;
                if proof == Proof::Complete {
                    proof = Proof::NeedsReference;
                }
                return Some(());
            }
            if new.get("texture_map").is_some() {
                return None;
            }
            let mut plain = old.clone();
            plain.as_object_mut()?.remove("texture_map");
            self.form(&plain, new, offset).then_some(())?;
            proof = Proof::NeedsProjections;
            Some(())
        };
        let active = self.old.active(old)?;
        if active.is_empty() || active.iter().any(|f| f.get("repeat").is_some()) {
            return None;
        }
        let mut prior = active.iter();
        for form in &self.new.active(new)? {
            if let Some(rows) = form.get("repeat") {
                if form.get("profile").is_none() || form.get("void").is_some() {
                    return None;
                }
                for by in self.new.grid(rows, prior.len())? {
                    check(prior.next()?, form, Some(by))?;
                }
            } else {
                check(prior.next()?, form, None)?;
            }
        }
        prior.next().is_none().then_some(proof)
    }
}

/// A new profile can expose new, inactive alternatives. Compare the
/// complete sequence of visible solids, cuts and marks at the placement.
pub(super) fn same_rows(part: &Part, before: &Found, after: &Found) -> bool {
    Compare::placed(part, before, after).is_some_and(|check| ordered_rows(&check, before, after))
}

/// An entirely dormant set of host cuts cannot verify a new opening.
pub(super) fn same_cut_rows(part: &Part, before: &Found, after: &Found) -> bool {
    let Some(check) = Compare::placed(part, before, after) else { return false };
    let cutting = items(&before.builder.data["forms"]).iter().any(|form| {
        form["cuts"] == "host" && form.get("visible").is_none_or(|test| check.old.number(test).is_some_and(|value| value != 0.))
    });
    cutting && ordered_rows(&check, before, after)
}

fn ordered_rows(check: &Compare<'_>, before: &Found, after: &Found) -> bool {
    let (a, b) = (&before.builder.data, &after.builder.data);
    check.solids(&a["forms"], &b["forms"]).is_some()
        && check.ordered(&a["symbols"], &b["symbols"], Compare::same)
        && check.same(&a["plan_forms"], &b["plan_forms"])
}

pub(super) fn same_geometry(part: &Part, before: &Found, after: &Found) -> bool {
    let Some(check) = Compare::placed(part, before, after) else {
        return false;
    };
    let (a, b) = (&before.builder.data, &after.builder.data);
    let (left, right) = (items(&a["forms"]), items(&b["forms"]));
    left.len() == right.len()
        && left.iter().zip(right).all(|(x, y)| check.same_solid(x, y))
        && check.same(&a["symbols"], &b["symbols"])
        && check.same(&a["plan_forms"], &b["plan_forms"])
}

pub(super) fn coverage(part: &Part, before: &Found, after: &Found) -> Option<Proof> {
    let (a, b) = (&before.builder.data, &after.builder.data);
    let (old, new) = (items(&a["forms"]), items(&b["forms"]));
    if !after.builder.ordered_plan && (old.len() <= new.len() || new.iter().all(|f| f.get("repeat").is_none())) {
        return None;
    }
    let check = Compare::placed(part, before, after)?;
    check.same(&a["plan_forms"], &b["plan_forms"]).then_some(())?;
    check.ordered(&a["symbols"], &b["symbols"], Compare::same).then_some(())?;
    check.covers(old, new)
}

#[test]
fn profile_rows_verify_each_turn_the_cut_and_both_texture_frames() {
    use super::{SizeReplay, follow_profiles, gdl};
    use serde_json::json;
    let part = Part { signature: "WSYM".into(), ..Part::default() };
    let build = |compact: bool, shared: bool| {
        let mut b = Builder::new();
        b.profile_trial = compact;
        if compact {
            b.input("Width", "length", json!(600)).unwrap();
        }
        let mut cut =
            json!({"cuts":"host","void":true,"plane":"xz","profile":[[0,0],[600,0],[600,300],[300,300],[0,300]],"from":0,"to":100});
        let mut slat = json!({"plane":"xy","profile":[[10,0],[30,0],[30,8],[10,8]],"from":0,"to":20,
            "texture_map":{"projection":"box","points":[[10,0,0],[15,0,0],[10,5,0],[10,0,5]]}});
        if compact {
            cut["profile"] = json!([[0, 0], ["Width", 0], ["Width", 300], [0, 300]]);
            cut["profile_rows"] = json!([{"first":2,"points":1,"count":"Width/300","step":{"shift":[-300,0]}}]);
            slat["radial"] = json!({"count":"Width/300","step":{"turn":{"axis":[0,0,1],"origin":[0,0,0],"degrees":90}}});
            if shared {
                slat["texture_map"]["shared"] = json!(true);
            }
            b.data["forms"] = json!([cut, slat]);
        } else {
            let mut other = slat.clone();
            other["profile"] = json!([[0, 10], [0, 30], [-8, 30], [-8, 10]]);
            if !shared {
                other["texture_map"]["points"] = json!([[0, 10, 0], [0, 15, 0], [-5, 10, 0], [0, 10, 5]]);
            }
            b.data["forms"] = json!([cut, slat, other]);
        }
        b.data["symbols"] = json!([{"line":[[0,0],[600,0]]}]);
        Found {
            builder: b,
            attempt: gdl::Attempt { dialog: false, depth: "0".into(), stored: false, stopped: [false; 2] },
            notes: Vec::new(),
            held: if compact { Default::default() } else { ["Width".to_owned()].into() },
        }
    };
    for shared in [true, false] {
        let replay = |_, mode| {
            assert!(mode == SizeReplay::Profiles);
            Ok(build(true, shared))
        };
        let accepted = follow_profiles(&replay, build(false, shared), &part);
        assert!(accepted.builder.profile_trial);
        for path in [
            "/0/profile_rows/0/step/shift/0",
            "/1/radial/step/turn/degrees",
            "/1/radial/step/turn/origin/0",
            "/1/radial/count",
            "/1/texture_map/points/0/0",
        ] {
            let mut changed = build(true, shared);
            *changed.builder.data["forms"].pointer_mut(path).unwrap() = json!(3);
            assert!(!same_cut_rows(&part, &build(false, shared), &changed), "{path}");
        }
        assert!(!same_cut_rows(&part, &build(false, !shared), &accepted));
    }

    // The fixed script bakes the first rotation into its corners and
    // uses one combined turn for each texture. The live script keeps
    // a local reflection, a translation and a turn under the array.
    let mut fixed = build(false, false);
    let mut live = build(true, false);
    let forms = &mut fixed.builder.data["forms"];
    for (i, angle) in [(1, 90), (2, 180)] {
        forms[i]["texture_map"] = json!({"projection":"box",
            "points":[[0,-10,0],[0,-15,0],[5,-10,0],[0,-10,-5]],
            "transforms":[{"turn":{"axis":[0,0,1],"origin":[0,0,0],"degrees":angle}}]});
    }
    let seed = &mut live.builder.data["forms"][1];
    seed["profile"] = json!([[0, -10], [0, -30], [8, -30], [8, -10]]);
    let first = json!({"turn":{"axis":[0,0,1],"origin":[0,0,0],"degrees":"Width/10+30"}});
    seed["transforms"] = json!([first]);
    seed["texture_map"] = json!({"projection":"box","points":[[0,0,0],[0,-5,0],[5,0,0],[0,0,5]],
        "transforms":[first,{"move":[0,-10,0]},{"scale":{"axis":[0,0,1],"origin":[0,0,0],"by":-1}}]});
    assert!(same_cut_rows(&part, &fixed, &live));
    for path in [
        "/transforms/0/turn/degrees",
        "/transforms/0/turn/axis/1",
        "/texture_map/transforms/0/turn/origin/0",
        "/texture_map/transforms/1/move/1",
        "/texture_map/transforms/2/scale/by",
    ] {
        let value = &mut live.builder.data["forms"][1];
        let saved = std::mem::replace(value.pointer_mut(path).unwrap(), json!(2));
        assert!(!same_cut_rows(&part, &fixed, &live), "{path}");
        *live.builder.data["forms"][1].pointer_mut(path).unwrap() = saved;
    }
}

#[test]
fn branch_search_placed_profile_tracks_the_selected_finish_through_aliases() {
    let mut b = Builder::new();
    b.shared.on = true;
    for key in ["Input_trim", "Input_frame"] {
        b.named.insert(key.into(), ("material", "Timber".into()));
    }
    let old = b.shared.named("if(Mode>1,Input_trim,Input_frame)".into(), 0).unwrap();
    let new = b.shared.named(format!("if(Mode=3,Input_frame,{old})"), 0).unwrap();
    let at = |n| At(BTreeMap::from([("Mode".to_owned(), n)]));
    let compare = |n| Compare { old: at(n), new: at(n), drafts: [&b, &b] };
    assert!(compare(2.).same_attribute("Input_trim", &new));
    assert!(compare(1.).same_attribute("Input_frame", &new));
    assert!(!compare(3.).same_attribute("Input_trim", &new));
    assert!(!compare(1.).same_attribute("Input_trim", &new));
    assert!(At(BTreeMap::new()).attribute(&b, &new).is_none());
}

#[test]
fn opening_master_compact_rows_reject_a_changed_step_pivot_cut_or_plan() {
    use super::gdl;
    use serde_json::json;
    let form = |z: i32| {
        json!({
            "plane":"xz", "from":"Face", "to":"Face+20",
            "profile":[[0,z],[500,z],[500,z+10],[0,z+10]],
            "transforms":[{"turn":{"axis":[1,0,0],"degrees":15,"origin":[0,"Face",z]}}]
        })
    };
    let draft = |compact| {
        let mut builder = Builder::new();
        builder.input("Height", "length", json!(600)).unwrap();
        builder.input("Span", "length", json!(500)).unwrap();
        builder.named.insert("Input_dash".into(), ("line", "Thin".into()));
        builder.shared.on = true;
        if compact {
            builder.shared.named("Height+20".into(), 0).unwrap();
        }
        let style = builder.shared.named("if(Height>0,Input_dash,0)".into(), 0).unwrap();
        builder.data["symbols"] = json!([{"line":[[0,0],["Span",0]],"style":style}]);
        let cut = json!({"cuts":"host","void":true,"plane":"xz","profile":[[0,0],[500,0],[500,600],[0,600]]});
        builder.data["forms"] = if compact {
            let mut first = form(0);
            first["repeat"] = json!([["rounddown(Height / 200)", 0, 0, 200]]);
            json!([cut, first])
        } else {
            json!([cut, form(0), form(200), form(400)])
        };
        Found {
            builder,
            attempt: gdl::Attempt { dialog: false, depth: "0".into(), stored: false, stopped: [false; 2] },
            notes: Vec::new(),
            held: Default::default(),
        }
    };
    let equivalent = |part: &Part, a: &Found, b: &Found| coverage(part, a, b) == Some(Proof::Complete);
    let (part, fixed) = (Part::default(), draft(false));
    assert!(equivalent(&part, &fixed, &draft(true)));
    let (mut explicit, mut row) = (draft(false), draft(true));
    row.builder.data["forms"][1]["allow_surface"] = json!(true);
    row.builder.data["forms"][1]["to"] = json!("Face+Span/25");
    assert!(equivalent(&part, &explicit, &row));
    row.builder.data["forms"][1]["to"] = json!("Face+Span/20");
    assert!(!equivalent(&part, &explicit, &row));
    row.builder.data["forms"][1]["to"] = json!("Face");
    for form in &mut explicit.builder.data["forms"].as_array_mut().unwrap()[1..] {
        form["to"] = json!("Face");
    }
    assert!(!equivalent(&part, &explicit, &row));
    let (mut explicit, mut row) = (draft(false), draft(true));
    let hidden = json!({"visible":"Span < 0","profile":[[0,0],[1,0],[0,1]],"from":0,"to":1});
    explicit.builder.data["forms"].as_array_mut().unwrap().insert(1, hidden.clone());
    row.builder.data["forms"].as_array_mut().unwrap().push(hidden);
    row.builder.data["forms"][2]["repeat"] = json!([["unavailable", 1, 0, 0]]);
    row.builder.data["symbols"].as_array_mut().unwrap().push(json!({"visible":"Span < 0","line":[[0,0],[1,0]]}));
    assert!(equivalent(&part, &explicit, &row));
    for which in ["forms", "symbols"] {
        let guard = if which == "forms" { 2 } else { 1 };
        for value in ["1", "Unknown"] {
            row.builder.data[which][guard]["visible"] = json!(value);
            assert!(!equivalent(&part, &explicit, &row));
        }
        row.builder.data[which][guard]["visible"] = json!("0");
    }
    explicit.builder.data["forms"][1]["visible"] = json!("1");
    assert!(!equivalent(&part, &explicit, &row));
    let (mut explicit, mut row) = (draft(false), draft(true));
    let axes = json!({"points":[[0,0,0],[1,0,0],[0,1,0],[0,0,1]],"projection":"box"});
    for obj in [&mut explicit, &mut row] {
        let mut panel = form(800);
        panel["texture_map"] = axes.clone();
        obj.builder.data["forms"].as_array_mut().unwrap().insert(0, panel);
    }
    let key = "texture_map";
    row.builder.data["forms"][0][key]["enabled"] = json!("Span > 0");
    assert!(equivalent(&part, &explicit, &row));
    row.builder.data["forms"][0][key]["points"][1][0] = json!(2);
    assert!(!equivalent(&part, &explicit, &row));
    row.builder.data["forms"][0][key]["points"][1][0] = json!(1);
    row.builder.data["forms"][0][key]["enabled"] = json!("0");
    assert!(!equivalent(&part, &explicit, &row));
    row.builder.data["forms"][0][key]["enabled"] = json!("Unknown");
    assert!(!equivalent(&part, &explicit, &row));
    let (mut explicit, mut row) = (draft(false), draft(true));
    for i in 1..=3 {
        explicit.builder.data["forms"][i][key] = axes.clone();
    }
    row.builder.data["forms"][1][key] = axes.clone();
    row.builder.data["forms"][1][key]["shared"] = json!(true);
    assert!(equivalent(&part, &explicit, &row));
    explicit.builder.data["forms"][2][key]["points"][0][0] = json!(10);
    assert!(!equivalent(&part, &explicit, &row));
    let (mut explicit, mut grid) = (draft(false), draft(true));
    let pane = |x: i32, y: i32, z: i32| {
        json!({"plane":"xz","from":y,"to":y+5,"no_volume":true,
        "profile":[[x,z],[x+50,z],[x+50,z+70],[x,z+70]]})
    };
    let mut panes = vec![];
    for y in [0, 20] {
        for x in [0, 100, 200] {
            for z in [0, 90] {
                panes.push(pane(x, y, z));
            }
        }
    }
    explicit.builder.data["forms"] = json!(panes);
    let mut seed = pane(0, 0, 0);
    seed["repeat"] = json!([[2, 0, 0, 90], [3, 100, 0, 0], [2, 0, 20, 0]]);
    grid.builder.data["forms"] = json!([seed]);
    assert!(equivalent(&part, &explicit, &grid));
    grid.builder.data["forms"][0]["no_volume"] = json!(false);
    assert!(!equivalent(&part, &explicit, &grid));
    grid.builder.data["forms"][0]["no_volume"] = json!(true);
    for changed in [
        json!([[3, 100, 0, 0], [2, 0, 0, 90], [2, 0, 20, 0]]),
        json!([[2, 0, 0, 90], [3, 100, 0, 0], [2, 0, 19, 0]]),
        json!([[2, 0, 0, 90], [3, 100, 0, 0], [2, 0, 20, 0], [1, 1, 1, 1]]),
        json!([[2, 0, 0, 90], [4, 100, 0, 0], [2, 0, 20, 0]]),
    ] {
        grid.builder.data["forms"][0]["repeat"] = changed;
        assert!(!equivalent(&part, &explicit, &grid));
    }
    let mut renamed = draft(true);
    renamed.builder.named.get_mut("Input_dash").unwrap().1 = "Wide".into();
    assert!(!equivalent(&part, &fixed, &renamed));
    let (mut original, mut unknown) = (draft(false), draft(true));
    for pair in [&mut original, &mut unknown] {
        pair.builder.data["symbols"][0]["line"][1][0] = json!("local[1][1]");
    }
    assert!(!equivalent(&part, &original, &unknown));
    for (path, changed) in [
        ("/parameters/1/value", json!(550)),
        ("/parameters/0/value", json!(650)),
        ("/forms/1/repeat/0/0", json!(2)),
        ("/forms/1/repeat/0/3", json!(201)),
        ("/forms/1/transforms/0/turn/origin/2", json!(10)),
        ("/forms/1/transforms/0/turn/axis/1", json!(1)),
        ("/forms/1/profile/1/0", json!("Missing")),
        ("/forms/0/profile/1/0", json!(501)),
        ("/symbols/0/line/1/0", json!(499)),
    ] {
        let mut other = draft(true);
        *other.builder.data.pointer_mut(path).unwrap() = changed;
        assert!(!equivalent(&part, &fixed, &other), "{path}");
    }
}
