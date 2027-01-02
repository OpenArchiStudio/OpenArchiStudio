//! Cutting planes and shapes as native voids. Each takes only the solids drawn
//! between it and its CUTEND, through a group of theirs, so its place and size
//! may follow the inputs.
use super::*;
use flow::both;

/// A formula shorter than this can stand in another and still be read.
const LONGEST: usize = 900;

/// CUTFORM status bits. The vertex masks are a separate set of flags.
const EXTENT: i32 = 8 | 16;
const INTERSECTION: i32 = 32;
const HIDDEN_EDGES: i32 = 64 | 128;
const SIDE_MATERIALS: i32 = 256;
const CUT_STATUS: i32 = 1 | 2 | EXTENT | INTERSECTION | HIDDEN_EDGES | SIDE_MATERIALS;

/// A void still to be listed after the forms it takes, those from `start` on.
/// Its own `visible` is the test it was opened under.
#[derive(Clone, PartialEq)]
struct Tool {
    start: usize,
    void: Value,
}

#[derive(Clone, PartialEq)]
pub(in super::super) struct Cut {
    id: usize,
    tools: Vec<Tool>,
    /// One arm alone pushed this cut. Only the same arm may pop it.
    only: Option<String>,
}

/// Whether every placement passing one test also passes the other. Keep an
/// unknown result on the ordinary path that replays both complete views.
fn implies(b: &Builder, guard: &Option<String>, required: &Option<String>) -> bool {
    let Some(test) = required else { return true };
    guard == required
        || cases::settled(&b.shared, guard, &flow::negated(test)) == Some(0.)
        || b.profile_trial && guard.as_ref().is_some_and(|g| same_switch(b, g, test, 0))
}

// A section may multiply a dialog switch by a comparison with the
// current row. Both factors must always yield zero or one, regardless
// of the particular placement. Limit visits even for shared subexpressions.
fn binary_switch(b: &Builder, text: &str, left: &mut usize) -> bool {
    if *left == 0 {
        return false;
    }
    *left -= 1;
    if let Some(value) = Shared::lookup(&b.shared.list.borrow(), text) {
        return binary_switch(b, value, left);
    }
    if let Some(value) = numeric(text) {
        return value == 0. || value == 1.;
    }
    if let Some((a, "*", c)) = algebra::sides(text) {
        return binary_switch(b, a, left) && binary_switch(b, c, left);
    }
    algebra::is_test(text) || b.data["parameters"].as_array().is_some_and(|v| v.iter().any(|p| p["name"] == text && p["kind"] == "yesno"))
}

/// A guarded niche may carry one material per vertex in one arm and
/// none in the other. Only a proven binary term can supply the numeric
/// bit. The number of arguments is never evidence for a switch value.
fn cut_statuses(b: &Builder, status: &str) -> Option<BTreeSet<i64>> {
    fn fixes(b: &Builder, term: &str, on: bool, fixed: &mut BTreeMap<String, bool>, left: &mut usize) {
        if *left == 0 {
            return;
        }
        *left -= 1;
        if binary_switch(b, term, &mut 32) {
            fixed.insert(term.to_owned(), on);
        }
        if let Some(alias) = Shared::lookup(&b.shared.list.borrow(), term) {
            fixes(b, alias, on, fixed, left);
        } else if let Some(inner) = term.strip_prefix("not").and_then(algebra::inner) {
            fixes(b, inner, !on, fixed, left);
        } else if let Some(inner) = term.strip_prefix(if on { "and" } else { "or" }).and_then(algebra::inner)
            && let Ok(parts) = arguments(inner)
        {
            // A true conjunction or a false disjunction fixes every term.
            for part in parts.into_iter().rev() {
                fixes(b, part, on, fixed, left);
            }
        }
    }
    let mut fixed = BTreeMap::new();
    if let Some(guard) = &b.guard {
        fixes(b, guard, true, &mut fixed, &mut 32);
    }
    cells::whole_given(b, status, fixed)
}

/// CUTEND can test the switch itself where the cut explicitly tested
/// equality to one, including under the same enclosing guards.
fn same_switch(b: &Builder, a: &str, c: &str, depth: u8) -> bool {
    if a == c {
        return true;
    }
    if depth >= 12 {
        return false;
    }
    let (left, right) = (b.shared.formula(a), b.shared.formula(c));
    let (x, y) = (left.as_deref().unwrap_or(a), right.as_deref().unwrap_or(c));
    let yes = |name: &str, flag: &str, test: &str| {
        let Some((l, "=", r)) = algebra::sides(test) else { return false };
        let same = |term: &str| term == name || term == flag;
        ((same(l) && numeric(r) == Some(1.)) || (same(r) && numeric(l) == Some(1.))) && binary_switch(b, flag, &mut 32)
    };
    if x == y || yes(a, x, y) || yes(c, y, x) {
        return true;
    }
    if let (Some(first), Some(second)) = (x.strip_prefix("not").and_then(algebra::inner), y.strip_prefix("not").and_then(algebra::inner)) {
        return same_switch(b, first, second, depth + 1);
    }
    fn arms(t: &str) -> Option<(&str, &str)> {
        let parts = arguments_up_to(t.strip_prefix("and(")?.strip_suffix(')')?, 2).ok()?;
        let &[parent, test] = parts.as_slice() else { return None };
        Some((parent, test))
    }
    matches!((arms(x),arms(y)),(Some((parent,first)),Some((other,second))) if parent==other && same_switch(b,first,second,depth+1))
}

impl Cut {
    pub(super) fn new(b: &mut Builder, voids: Vec<Value>) -> Result<Self> {
        let start = b.data["forms"].as_array().ok_or("missing forms")?.len();
        Ok(Self::of(b, voids.into_iter().map(|void| Tool { start, void }).collect()))
    }

    fn of(b: &mut Builder, tools: Vec<Tool>) -> Self {
        b.opened += 1;
        Self { id: b.opened, tools, only: None }
    }

    /// An explicit CUTEND must pop the same level wherever it runs.
    /// The implicit end of a section always closes every remaining level.
    pub(super) fn end(self, b: &mut Builder) -> Result<()> {
        if let Some(test) = &self.only
            && !(implies(b, &b.guard, &self.only) && implies(b, &self.only, &b.guard))
        {
            b.choose_cut(test);
            // No level was closed. A probe that retains a partial
            // model must still close this plane at the end of the scope.
            if b.loop_cases.as_ref().is_some_and(|trial| trial.try_contours) {
                b.cuts.push(self);
            }
            return Err("conditional cutting plane".into());
        }
        self.close(b)
    }

    /// List its voids, each after the solids it takes and only for the inputs
    /// that are here.
    pub(super) fn close(mut self, b: &mut Builder) -> Result<()> {
        // Forms get the group of the innermost cut they are in, so the tool
        // that takes the fewest names them first.
        self.tools.sort_by_key(|tool| std::cmp::Reverse(tool.start));
        let outer = b.guard.clone();
        for Tool { start, mut void } in self.tools {
            b.step()?;
            let mut forms = b.data["forms"].take();
            let own = forms.as_array_mut().and_then(|list| list.get_mut(start..)).unwrap_or_default();
            let groups = grouped(b, own);
            b.data["forms"] = forms;
            if groups.is_empty() {
                continue;
            }
            void["cut_groups"] = json!(groups);
            let opened = void["visible"].as_str().map(str::to_owned);
            b.guard = both(&b.shared, &opened, &outer)?;
            b.push("forms", void)?;
        }
        b.guard = outer;
        Ok(())
    }
}

/// The groups of the solids in `forms`, those with none put in one of their own.
pub(super) fn grouped(b: &mut Builder, forms: &mut [Value]) -> Vec<String> {
    let mut groups = Vec::new();
    let mut fresh = None;
    for form in forms.iter_mut().filter(|form| form.get("void").is_none()) {
        let name = match form["group"].as_str() {
            Some(name) => name.to_owned(),
            None => {
                let name = fresh.get_or_insert_with(|| b.group()).clone();
                form["group"] = json!(name);
                name
            }
        };
        if !groups.contains(&name) {
            groups.push(name);
        }
    }
    groups
}

/// These forms with groups of their own, apart from any other use of the same ones.
pub(super) fn apart(b: &mut Builder, mut forms: Vec<Value>) -> Result<Vec<Value>> {
    let mut names = BTreeMap::new();
    for form in &mut forms {
        b.step()?;
        let mut rename = |name: &mut Value| {
            let known = name.as_str().unwrap_or_default().to_owned();
            *name = json!(names.entry(known).or_insert_with(|| b.group()));
        };
        form.get_mut("group").into_iter().for_each(&mut rename);
        form.get_mut("cut_groups").and_then(Value::as_array_mut).into_iter().flatten().for_each(&mut rename);
    }
    Ok(forms)
}

/// Each solid of `forms` with the voids that cut it.
fn solids(forms: &[Value]) -> Vec<(&Value, Vec<&Value>)> {
    let mut found: Vec<(&Value, Vec<&Value>)> = Vec::new();
    for form in forms {
        if form.get("void").is_none() {
            found.push((form, Vec::new()));
            continue;
        }
        let groups = form["cut_groups"].as_array();
        for (_, voids) in found.iter_mut().filter(|(solid, _)| groups.is_none_or(|groups| groups.contains(&solid["group"]))) {
            voids.push(form);
        }
    }
    found
}

/// The solids of `forms` nothing cuts, and each of the others with its own voids.
fn parted(forms: &[Value]) -> Result<(Vec<Value>, Vec<Vec<Value>>)> {
    // One void may apply to many solids. Bound the expanded copies before
    // cloning profiles and their coordinate formulas for each solid.
    let mut left = MAX_FORMS;
    let (mut whole, mut cut) = (Vec::new(), Vec::new());
    for (solid, voids) in solids(forms) {
        left = left.checked_sub(1 + voids.len()).ok_or("group limit")?;
        if voids.is_empty() {
            whole.push(solid.clone());
        } else {
            cut.push(std::iter::once(solid).chain(voids).cloned().collect());
        }
    }
    Ok((whole, cut))
}

/// What each tool does to a solid: takes what is inside of it, or leaves only that.
#[derive(Clone, Copy, PartialEq)]
enum Side {
    Out,
    In,
}

/// A prism can reduce to a sheet. A copy used as a cutting tool must have depth.
/// Leave the checks on meshes and polyhedra in place, including the ban on open cutters.
fn tool_depth(b: &Builder, tool: &Value) -> Result<Option<String>> {
    if tool["allow_surface"] != true || !tool["mesh"].is_null() || !tool["polyhedron"].is_null() {
        return Ok(None);
    }
    let (Some(from), Some(to)) = (tool["from"].as_str(), tool["to"].as_str()) else { return Ok(None) };
    if from == to {
        return Ok(Some("0".into()));
    }
    let (a, c) = (b.shared.keep(from.into())?, b.shared.keep(to.into())?);
    b.shared.keep(format!("({c})>({a})")).map(Some)
}

/// A copy of `base` worked by `tools`. What is to lie inside a body is there only while that body is.
fn worked(b: &mut Builder, base: &[Value], tools: &[(&Value, Side)]) -> Result<Vec<Value>> {
    if base.len() + tools.len() > MAX_FORMS {
        return Err("group limit".into());
    }
    let mut forms = apart(b, base.to_vec())?;
    let groups = grouped(b, &mut forms);
    if groups.is_empty() {
        return Ok(forms);
    }
    let visible = |form: &Value| form["visible"].as_str().map(str::to_owned);
    let mut test = None;
    for (tool, _) in tools.iter().filter(|(_, side)| *side == Side::In) {
        if tool.get("repeat").is_some() || tool.get("radial").is_some() {
            return Err("intersection with a repeated group".into());
        }
        test = both(&b.shared, &test, &visible(tool))?;
        test = both(&b.shared, &test, &tool_depth(b, tool)?)?;
    }
    if test.is_some() {
        for form in &mut forms {
            form["visible"] = json!(both(&b.shared, &visible(form), &test)?);
        }
    }
    for (tool, side) in tools {
        b.step()?;
        let mut form = (*tool).clone();
        if let Some(void) = form.as_object_mut() {
            // A cutter has no schedule volume of its own. Leave that setting
            // on the source pane when copying its outline for a subtraction.
            for key in ["material", "group", "cut_groups", "no_volume"] {
                void.remove(key);
            }
            if *side == Side::In {
                void.remove("visible");
                void.insert("inside".into(), json!(true));
            }
            if let Some(depth) = tool_depth(b, tool)? {
                void.remove("allow_surface");
                let prior = void.get("visible").and_then(Value::as_str).map(str::to_owned);
                void.insert("visible".into(), json!(flow::guard(&b.shared, &prior, &depth)?));
            }
        }
        form["void"] = json!(true);
        form["cuts"] = json!("forms");
        form["cut_groups"] = json!(groups);
        forms.push(form);
    }
    Ok(forms)
}

/// A void of `voids` that itself leaves only what is inside of it can't be told as one body.
fn bodies<'a>(voids: &[&'a Value]) -> Result<Vec<&'a Value>> {
    if voids.iter().any(|void| void.get("inside").is_some()) { Err("group of a cut intersection".into()) } else { Ok(voids.to_vec()) }
}

/// A named cutter already has its own trimming planes. It cannot itself
/// become part of a deeper cutter without a further Boolean operation.
fn nested_tool(form: &Value) -> bool {
    form.get("void").is_some() && form.get("group").is_some()
}

/// Can these tools keep their own trims without introducing another nesting level?
/// All members of each group must precede every trimmer that names it.
fn trimmable(others: &[Value], allow_finite: bool) -> bool {
    let mut groups = BTreeSet::new();
    let mut trimmed = BTreeSet::new();
    for form in others {
        if form.get("repeat").is_some() || form.get("radial").is_some() {
            return false;
        }
        if form.get("void").is_none() {
            let Some(name) = form["group"].as_str() else { return false };
            if trimmed.contains(name) || form.get("reach").is_some() {
                return false;
            }
            groups.insert(name);
            continue;
        }
        let Some(targets) = form["cut_groups"].as_array() else { return false };
        if targets.is_empty() || form["cuts"] != "forms" || form.get("inside").is_some() && form.get("reach").is_some() {
            return false;
        }
        let finite = allow_finite && form.get("reach").is_none();
        if !finite
            && (!matches!(form["reach"].as_str(), Some("above" | "below"))
                || !form.as_object().is_some_and(|o| {
                    o.keys().all(|k| {
                        matches!(k.as_str(), "void" | "cuts" | "cut_groups" | "plane" | "from" | "to" | "reach" | "transforms" | "visible")
                    })
                }))
        {
            return false;
        }
        let mut seen = BTreeSet::new();
        for target in targets {
            let Some(name) = target.as_str() else { return false };
            if !groups.contains(name) || !seen.insert(name) {
                return false;
            }
            trimmed.insert(name);
        }
    }
    groups == trimmed
}

/// A minus the union of clipped bodies. Trim the blades in the kernel
/// before subtracting them from A. Each shared void remains editable.
fn bounded(b: &mut Builder, forms: Vec<Value>, others: Vec<Value>) -> Result<Vec<Value>> {
    if forms.len() + others.len() > MAX_FORMS {
        return Err("group limit".into());
    }
    if forms.iter().all(|f| f.get("void").is_some()) {
        return Ok(forms);
    }
    let blades: Vec<_> = others.iter().filter(|f| f.get("void").is_none()).map(|f| (f, Side::Out)).collect();
    let mut made = worked(b, &forms, &blades)?;
    let mut tools = made.split_off(forms.len()).into_iter();
    for original in others {
        if original.get("void").is_some() {
            b.step()?;
            made.push(original);
        } else {
            let mut tool = tools.next().ok_or("missing group cutter")?;
            tool["group"] = original["group"].clone();
            made.push(tool);
        }
    }
    Ok(made)
}

/// `forms` less the bodies of `others`. Where one of them is cut itself, what its own voids take of it stays.
pub(super) fn difference(b: &mut Builder, forms: Vec<Value>, others: Vec<Value>) -> Result<Vec<Value>> {
    if others.iter().any(nested_tool) {
        return Err("nested clipped group cutter".into());
    }
    // Keep the existing limit on the number of solid/void pairs.
    let (whole, cut): (Vec<_>, Vec<_>) = parted(&others)?;
    // A minus (B intersect C) needs the actual clipped B. Treating C as
    // another subtractive void would remove the opposite part of B.
    if !b.defer_intersections && whole.is_empty() && others.iter().any(|f| f["inside"] == true) && trimmable(&others, true) {
        return bounded(b, forms, others);
    }
    if cut.len() > 1 && whole.is_empty() {
        // Subtracting a body with n holes the long way copies the input
        // n+1 times, adding one subtraction and two intersections per hole.
        // On repeated differences the product can exceed the form budget
        // even for a handful of tools. Keep their original voids instead.
        let mut count = forms.len();
        let overflow = cut.iter().any(|body| {
            count = count * body.len() + 2 * body.len() - 1;
            count > MAX_FORMS
        });
        if (overflow || !b.testing_branches()) && trimmable(&others, overflow) {
            return bounded(b, forms, others);
        }
    }
    if cut.len() > 1 {
        let mut made = if whole.is_empty() { forms } else { difference(b, forms, whole)? };
        for other in cut {
            made = difference(b, made, other)?;
        }
        return Ok(made);
    }
    let others: Vec<Value> = whole.into_iter().chain(cut.into_iter().flatten()).collect();
    let others = solids(&others);
    let all: Vec<_> = others.iter().map(|(solid, _)| (*solid, Side::Out)).collect();
    let mut made = worked(b, &forms, &all)?;
    let mut cut = others.iter().enumerate().filter(|(_, (_, voids))| !voids.is_empty());
    let Some((i, (solid, voids))) = cut.next() else { return Ok(made) };
    if cut.next().is_some() {
        return Err("group difference with cut solids".into());
    }
    for void in bodies(voids)? {
        let mut tools = vec![(*solid, Side::In), (void, Side::In)];
        tools.extend(all.iter().enumerate().filter(|(k, _)| *k != i).map(|(_, tool)| *tool));
        if made.len() + forms.len() + tools.len() > MAX_FORMS {
            return Err("group limit".into());
        }
        made.extend(worked(b, &forms, &tools)?);
    }
    Ok(made)
}

/// What `forms` and the bodies of `others` have in common.
pub(super) fn common(b: &mut Builder, forms: Vec<Value>, others: Vec<Value>) -> Result<Vec<Value>> {
    if others.iter().any(nested_tool) {
        return Err("nested clipped group cutter".into());
    }
    let mut made = Vec::new();
    for (solid, voids) in solids(&others) {
        let mut tools = vec![(solid, Side::In)];
        tools.extend(bodies(&voids)?.into_iter().map(|void| (void, Side::Out)));
        if made.len() + forms.len() + tools.len() > MAX_FORMS {
            return Err("group limit".into());
        }
        made.extend(worked(b, &forms, &tools)?);
    }
    Ok(made)
}

/// Drop the groups of voids that take everything before them, and the names no void then reads.
pub(in super::super) fn settle(forms: &mut [Value]) {
    // When copied, a trimmed cutter must address only the copies of its
    // targets. Keep their explicit groups even if all solids are selected.
    let mut scoped = BTreeSet::new();
    for tool in forms.iter().filter(|f| nested_tool(f)) {
        scoped.extend(tool["group"].as_str().map(str::to_owned));
        scoped.extend(tool["cut_groups"].as_array().into_iter().flatten().filter_map(|v| v.as_str().map(str::to_owned)));
    }
    let mut before: Vec<Option<String>> = Vec::new();
    let mut read = BTreeSet::new();
    for form in forms.iter_mut() {
        let own: Vec<String> = form["cut_groups"].as_array().into_iter().flatten().filter_map(|v| v.as_str().map(str::to_owned)).collect();
        if form.get("void").is_none() {
            let group = form["group"].as_str().map(str::to_owned);
            if !before.contains(&group) {
                before.push(group);
            }
        } else if !own.iter().any(|g| scoped.contains(g))
            && before.iter().all(|group| group.as_ref().is_some_and(|group| own.contains(group)))
        {
            if let Some(void) = form.as_object_mut() {
                void.remove("cut_groups");
            }
        } else {
            read.extend(own);
        }
    }
    for form in forms.iter_mut().filter(|form| form["group"].as_str().is_some_and(|group| !read.contains(group))) {
        if let Some(solid) = form.as_object_mut() {
            solid.remove("group");
        }
    }
}

/// A batch of planes may be opened in one arm and closed by the same
/// condition later. Their common prefix must be the same stack by identity.
pub(super) fn join_branch(b: &mut Builder, known: usize, test: &str, yes: Vec<Cut>, no: Vec<Cut>) -> Option<Vec<Cut>> {
    if yes.len() == no.len() {
        return join(b, known, yes, no);
    }
    let opposite = flow::negated(test);
    let (mut longer, shorter, here, there) =
        if yes.len() > no.len() { (yes, no, test, opposite.as_str()) } else { (no, yes, opposite.as_str(), test) };
    let (prefix, extra) = longer.split_at_mut(shorter.len());
    if prefix.iter().zip(&shorter).any(|(a, b)| a.id != b.id) {
        return None;
    }
    if extra.iter().all(|cut| cut.id > known) {
        let active = flow::guard(&b.shared, &b.guard, here).ok()?;
        for cut in extra {
            // The arm may itself have opened a plane only in a nested branch.
            cut.only = both(&b.shared, &active, &cut.only).ok()?;
            for tool in &mut cut.tools {
                let opened = tool.void["visible"].as_str().map(str::to_owned);
                tool.void["visible"] = json!(both(&b.shared, &cut.only, &opened).ok()?);
            }
        }
        return Some(longer);
    }
    // Discard only copies that were never active in the surviving arm.
    let closed = flow::guard(&b.shared, &b.guard, there).ok()?;
    extra.iter().all(|cut| cut.id <= known && cut.only.is_some() && implies(b, &cut.only, &closed)).then_some(shorter)
}

/// Two adjacent conditional CUTENDs without intervening operations can
/// close a pair in opening order. The number of active planes is unchanged
/// by permuting these two pops, but each tool must retain its own start.
pub(super) fn close_pair(b: &mut Builder, inherited: usize, first: &str, second: &str) -> Result<bool> {
    let Some([.., one, two]) = b.cuts.get(inherited..) else { return Ok(false) };
    let matches = |cut: &Cut, test: &str| {
        let Some(active) = &cut.only else { return false };
        let Some(parent) = &b.guard else { return active == test };
        let expected = format!("and({parent},{test})");
        *active == expected || b.shared.formula(active).as_ref() == Some(&expected)
    };
    if first == second || !matches(one, first) || !matches(two, second) {
        return Ok(false);
    }
    // The first IF has been charged. Account for the next IF and both
    // CUTENDs, closing the innermost tool before the outer one.
    b.step()?;
    for _ in 0..2 {
        b.step()?;
        b.cuts.pop().ok_or("missing cut")?.close(b)?;
    }
    Ok(true)
}

/// A loop that does nothing but close every cut opened by this section.
/// Individual passes need not test the same input as any single plane. Prove
/// the total on every reachable path before popping anything, in stack order.
pub(super) fn close_counted(b: &mut Builder, inherited: usize, count: &str, extra: Option<(&str, &BTreeSet<i64>)>) -> Result<bool> {
    let Some(own) = b.cuts.get(inherited..) else { return Ok(false) };
    if own.len() > 64 || !own.iter().any(|cut| cut.only.is_some()) {
        return Ok(false);
    }
    let mut left = format!("({count})");
    let mut charge = 0;
    if let Some((test, ends)) = extra {
        let (Some(&min), Some(&max)) = (ends.first(), ends.last()) else { return Ok(false) };
        if min < 0 || max > 64 {
            return Ok(false);
        }
        // A loop retry may know only a finite set of positive counts,
        // already guarded on the added geometry. Use the same thresholds
        // as the unrolled loop, not an unconstrained numeric input.
        if let Some(&known) = b.loop_cases.as_ref().and_then(|trial| trial.active.get(count)) {
            if min == 0 || ends.iter().fold(0_u64, |mask, n| mask | (1_u64 << (n - 1))) != known {
                return Ok(false);
            }
            left = min.to_string();
            for pass in min + 1..=max {
                let Ok(next) = limited(format!("({left})+(if(({pass})<=({count}),1,0))")) else { return Ok(false) };
                left = next;
            }
        }
        let Ok(total) = limited(format!("({left})*(if({test},2,1))")) else { return Ok(false) };
        left = total;
        // Each possible pass costs a loop step, CUTEND, IF and another
        // CUTEND. Tool processing below remains charged independently.
        charge = (2 * own.len()).max(4 * max as usize);
    }
    for cut in own {
        let term = cut.only.as_ref().map_or_else(|| "1".into(), |test| format!("if({test},1,0)"));
        let Ok(next) = limited(format!("({left})-({term})")) else { return Ok(false) };
        left = next;
    }
    if cases::settled(&b.shared, &b.guard, &left) != Some(0.) {
        return Ok(false);
    }
    for _ in 0..charge {
        b.step()?;
    }
    while b.cuts.len() > inherited {
        if extra.is_none() {
            b.step()?;
            b.step()?;
        }
        b.cuts.pop().ok_or("missing cut")?.close(b)?;
    }
    Ok(true)
}

#[test]
fn branch_cut_pair_leaves_an_unproven_count_and_the_callers_planes_alone() {
    let mut b = Builder::new();
    b.shared.on = true;
    let inherited = Cut::new(&mut b, Vec::new()).unwrap();
    let mut local = Cut::new(&mut b, Vec::new()).unwrap();
    local.only = Some("Inside".to_owned());
    b.cuts = vec![inherited, local];
    assert!(!close_counted(&mut b, 1, "if(Other,1,0)", None).unwrap());
    assert_eq!(b.cuts.len(), 2);
    assert!(close_counted(&mut b, 1, "if(Inside,1,0)", None).unwrap());
    assert_eq!(b.cuts.len(), 1);
}

#[test]
fn branch_cut_pair_repeated_closures_use_only_already_guarded_counts() {
    let mut b = Builder::new();
    b.shared.on = true;
    for pass in 1..=3 {
        let reached = (pass > 1).then(|| format!("({pass})<=(Count)"));
        let extra = reached.as_ref().map_or_else(|| "Extra".to_owned(), |test| format!("and({test},Extra)"));
        for condition in [reached, Some(extra)] {
            let mut cut = Cut::new(&mut b, Vec::new()).unwrap();
            cut.only = condition;
            b.cuts.push(cut);
        }
    }
    let ends = BTreeSet::from([1, 3]);
    assert!(!close_counted(&mut b, 0, "Count", Some(("Extra", &ends))).unwrap());
    assert_eq!(b.cuts.len(), 6);
    b.loop_cases.get_or_insert_with(Default::default).active.insert("Count".into(), 0b101);
    assert!(close_counted(&mut b, 0, "Count", Some(("Extra", &ends))).unwrap());
    assert_eq!((b.cuts.len(), b.steps), (0, 12));
}

#[test]
fn branch_cut_pair_repeated_closures_balance_each_path_before_popping() {
    let mut b = Builder::new();
    b.shared.on = true;
    for condition in [None, None, Some("Double"), Some("Second"), Some("and(Second,Double)")] {
        let mut cut = Cut::new(&mut b, Vec::new()).unwrap();
        cut.only = condition.map(str::to_owned);
        b.cuts.push(cut);
    }
    let ends = BTreeSet::from([1, 2]);
    let total = "if(Second,2,1)";
    assert!(!close_counted(&mut b, 1, total, Some(("Unrelated", &ends))).unwrap());
    assert!(!close_counted(&mut b, 0, total, Some(("Double", &ends))).unwrap());
    assert_eq!((b.cuts.len(), b.steps), (5, 0));
    b.limit = 7;
    assert!(close_counted(&mut b, 1, total, Some(("Double", &ends))).is_err());
    assert_eq!(b.cuts.len(), 5);
    b.limit = 16;
    assert!(close_counted(&mut b, 1, total, Some(("Double", &ends))).unwrap());
    assert_eq!((b.cuts.len(), b.steps), (1, 16));
}

/// What two ways through a script left open, where those opened since `known`
/// are of one way alone. None if it isn't the same cuts for both.
pub(super) fn join(b: &mut Builder, known: usize, yes: Vec<Cut>, no: Vec<Cut>) -> Option<Vec<Cut>> {
    if yes.len() != no.len() {
        return None;
    }
    let pair = |(a, other): (Cut, Cut)| match a.id == other.id {
        true => Some(a),
        false if a.id > known && other.id > known && a.only.is_none() && other.only.is_none() => {
            Some(Cut::of(b, a.tools.into_iter().chain(other.tools).collect()))
        }
        false => None,
    };
    yes.into_iter().zip(no).map(pair).collect()
}

/// A plane as its point, two directions along it and one to the side it takes.
type Plane = ([f64; 3], [[f64; 3]; 3]);

/// The plane CUTPLANE names by where it meets the axes, in metres.
fn crossing(values: &[f64], below: bool) -> Result<Plane> {
    let zeros = values.iter().filter(|v| **v == 0.).count();
    let upright = values.len() == 2 && zeros < 2;
    if values.len() == 3 && zeros > 1 {
        return Err("undefined cutting plane".into());
    }
    // Two axes met at the origin and one not at all give a plane of two axes.
    let through = if values.len() == 2 && zeros == 2 { Some(2) } else { values.iter().position(|v| *v == 0.).filter(|_| !upright) };
    let normal: [f64; 3] = std::array::from_fn(|k| match through {
        Some(axis) => f64::from(u8::from(axis == k)),
        None => values.get(k).filter(|v| **v != 0.).map_or(0., |v| 1. / v),
    });
    let square: f64 = normal.iter().map(|v| v * v).sum();
    if !(1e-18..=1e18).contains(&square) {
        return Err("invalid cutting plane".into());
    }
    let at = normal.map(|v| if through.is_some() { 0. } else { v / square });
    let least = (0..3).min_by(|&a, &b| normal[a].abs().total_cmp(&normal[b].abs())).unwrap_or(0);
    let u: [f64; 3] = std::array::from_fn(|k| f64::from(u8::from(k == least)) - normal[least] * normal[k] / square);
    let v = frame::cross(normal, u);
    Ok((at, [u, v, normal.map(|v| if below { -v } else { v })]))
}

/// What a cut takes that narrows from its outline to a point, or to an edge along the Y axis, over the axes' own plane. It
/// starts there, or as far `back` from there as is said.
fn tapered(b: &Builder, (ring, turns): &Ring, point: bool, tip: &[String], back: Option<&str>) -> Result<Value> {
    // A body that ends in nothing isn't one: the last of it is left out.
    const NEAREST: f64 = 0.9999;
    let [x, y, z, far] = tip else { return Err("invalid cutting shape".into()) };
    // To a point the depth is told along the way there, and to an edge across the plane.
    let way = match [x, y, z].map(|c| number(c)) {
        _ if !point || section::same(x, "0") && section::same(y, "0") => z.clone(),
        [Ok(x), Ok(y), Ok(z)] => (x.hypot(y).hypot(z) * z.signum()).to_string(),
        _ => b.shared.keep(format!("if(({z})<(0),-1,1)*sqrt(({x})^2+({y})^2+({z})^2)"))?,
    };
    let far = match (number(far), number(&way)) {
        (Ok(0.), _) => way.clone(),
        (Ok(far), Ok(way)) => (far.abs() * way.signum()).to_string(),
        _ => far.clone(),
    };
    let part = match (number(&far), number(&way)) {
        _ if section::same(&far, &way) => NEAREST.to_string(),
        (Ok(far), Ok(z)) if z == 0. || far / z > 1. || far / z <= 0. => return Err("invalid cutting shape".into()),
        (Ok(far), Ok(z)) => (far / z).min(NEAREST).to_string(),
        _ => b.shared.keep(format!("min({NEAREST},abs(({far})/({way})))"))?,
    };
    let start = match back.map(|back| (number(back), number(z), back)) {
        None => "0".to_owned(),
        Some((Ok(back), Ok(z), _)) => (-back / z.abs()).to_string(),
        Some((.., back)) => b.shared.keep(format!("-({back})/abs({z})"))?,
    };
    // The lower face and its elevation must exchange places together when
    // the tip passes to the other side of the sketch plane.
    let (start, part) = match number(z) {
        Ok(z) if z < 0. => (part, start),
        Ok(_) => (start, part),
        Err(_) => {
            let below = b.shared.keep(format!("({z})<(0)"))?;
            (b.shared.keep(format!("if({below},{part},{start})"))?, b.shared.keep(format!("if({below},{start},{part})"))?)
        }
    };
    let [x, y, z] = [x, y, z].map(|c| mm(c));
    let along = |from: &str, to: &str, part: &str| -> Result<String> {
        let way = add(to, &frame::scale(from, -1.));
        let way = number(from).and_then(|a| Ok(number(to)? - a)).map_or(way, |d| d.to_string());
        let step = frame::product(&way, part);
        Ok(match (number(from), number(&step)) {
            (Ok(a), Ok(d)) => (a + d).to_string(),
            _ => b.shared.keep(add(from, &step))?,
        })
    };
    let drawn = |part: &str| -> Result<Value> {
        let ends = ring.iter().map(|[a, c]| Ok([along(a, &x, part)?, if point { along(c, &y, part)? } else { c.clone() }]));
        let ends: Vec<[String; 2]> = ends.collect::<Result<_>>()?;
        let mut lines = section::lines(&ends[..ends.len() - 1], true);
        for (i, turn) in turns {
            lines.get_mut(*i).ok_or("missing arc start")?["turn"] = turn.clone();
        }
        Ok(json!(lines))
    };
    let (low, high) = (drawn(&start)?, drawn(&part)?);
    let (foot, end) = (along("0", &z, &start)?, along("0", &z, &part)?);
    let mut form = json!({"sketch":low,"top":high,"from":foot,"to":end});
    if !turns.is_empty() {
        form["circle_segments"] = frame::sides(b);
    }
    Ok(form)
}

fn cut_value<'a>(names: &'a [(String, String)], text: &'a str) -> &'a str {
    Shared::lookup(names, text).unwrap_or(text)
}

/// The axis per unit Z for a prismatic cut. A zero component stays zero.
/// A common scale can be removed only when Z has a proven sign (below).
fn sweep_axis(shared: &Shared, way: &[String]) -> Option<[f64; 3]> {
    let names = &shared.list.borrow();
    let [x, y, z] = way else { return None };
    let mut common = Vec::new();
    let denominator = algebra::factors(names, z, &mut common, &mut 64)?;
    if denominator == 0. || common.is_empty() {
        return None;
    }
    let ratio = |v: &str| {
        if numeric(v) == Some(0.) {
            return Some(0.);
        }
        let mut own = Vec::new();
        let coefficient = algebra::factors(names, v, &mut own, &mut 64)?;
        (own == common).then_some(coefficient / denominator)
    };
    let axis = [ratio(x)?, ratio(y)?, 1.];
    (axis[0].hypot(axis[1]).hypot(1.) < 1e9).then_some(axis)
}

/// Look only through conjunctions. Under a method which sets the transverse
/// offset to zero, abs(x² + z²) > epsilon proves a lower bound for |z|
/// only for those same two components, up to their signs.
fn long_enough(names: &[(String, String)], guard: &str, x: &str, z: &str, left: &mut usize) -> bool {
    if *left == 0 {
        return false;
    }
    *left -= 1;
    let guard = cut_value(names, guard);
    if let Some(inner) = guard.strip_prefix("and(").and_then(|s| s.strip_suffix(')')) {
        return arguments(inner).is_ok_and(|parts| parts.into_iter().any(|part| long_enough(names, part, x, z, left)));
    }
    let Some((length, ">", bound)) = algebra::sides(guard) else { return false };
    if !number(bound).is_ok_and(|square| square > 1e-18) {
        return false;
    }
    let Some(sum) = cut_value(names, length).strip_prefix("abs(").and_then(|s| s.strip_suffix(')')) else { return false };
    let Some((a, "+", c)) = algebra::sides(cut_value(names, sum)) else { return false };
    let offset = |square: &str, value: &str| {
        let Some((base, "2")) = algebra::power(cut_value(names, square)) else { return false };
        let value = cut_value(names, value);
        let value = match algebra::sides(value) {
            Some(("0", "-", inner)) => cut_value(names, inner),
            _ => value,
        };
        let base = cut_value(names, base);
        base == value
    };
    (offset(a, x) && offset(c, z)) || (offset(a, z) && offset(c, x))
}

/// A wall opening's sill can lie above the spring of its arch. The two
/// jambs would then run backwards across the arcs. Close the arch at its
/// spring and trim the resulting chords at the original sill. All three
/// levels can move independently after placement.
fn arch_sill(b: &Builder, void: &mut Value) -> Result<()> {
    if void["plane"] != "xz" || !void["profile_bounds"].is_null() || void["inside"] == true {
        return Ok(());
    }
    // Rectangular cuts have a profile and no sketch. IndexMut would insert a null
    // sketch, which is not a valid native sequence when the object is opened.
    let Some(lines) = void.get_mut("sketch").and_then(Value::as_array_mut).filter(|lines| lines.len() == 5) else { return Ok(()) };
    // Exactly one closed chain, in either direction, with two successive
    // arcs, vertical jambs of equal height and one horizontal base.
    let Some(start) = (0..5).find(|&i| lines[i]["turn"].is_null() && !lines[(i + 1) % 5]["turn"].is_null()) else {
        return Ok(());
    };
    let [up, first, last, down, base] = [0, 1, 2, 3, 4].map(|i| (start + i) % 5);
    if lines[last]["turn"].is_null()
        || !lines[down]["turn"].is_null()
        || !lines[base]["turn"].is_null()
        || (0..5).any(|i| !lines[i]["end"].is_array() || lines[i]["end"] != lines[(i + 1) % 5]["start"])
        || [up, down].iter().any(|&i| lines[i]["start"][0] != lines[i]["end"][0])
        || lines[up]["end"][1] != lines[down]["start"][1]
        || lines[base]["start"][1] != lines[base]["end"][1]
    {
        return Ok(());
    }
    let point = |i: usize, k: usize| {
        let value = lines[i]["end"][k].as_str().ok_or("missing arch coordinate")?;
        b.shared.keep(value.to_owned())
    };
    let (sill, spring, crown) = (point(base, 1)?, point(up, 1)?, point(first, 1)?);
    let (a, x, c) = (point(up, 0)?, point(first, 0)?, point(last, 0)?);
    let between = |a: &str, x: &str, c: &str| b.shared.keep(expr::combine(&expr::combine(a, "<", x)?, "and", &expr::combine(x, "<", c)?)?);
    let centred = b.shared.keep(expr::combine(&between(&a, &x, &c)?, "or", &between(&c, &x, &a)?)?)?;
    let cut = expr::combine(&between(&spring, &sill, &crown)?, "and", &centred)?;
    // Only the bottom is a clipping edge. Leave the other three sides at
    // the model's full coordinate extent, including for a bulging arc.
    const EXTENT: i32 = 1_000_000_000;
    let (foot, lower) = match number(&cut) {
        Ok(0.) => return Ok(()),
        Ok(_) => (spring, sill),
        Err(_) => {
            let cut = b.shared.keep(cut)?;
            (b.shared.keep(format!("if({cut},{spring},{sill})"))?, b.shared.keep(format!("if({cut},{sill},-{EXTENT})"))?)
        }
    };
    for (i, end) in [(up, "start"), (down, "end"), (base, "start"), (base, "end")] {
        lines[i][end][1] = json!(foot);
    }
    void["profile_bounds"] = json!([-EXTENT, lower, EXTENT, EXTENT]);
    Ok(())
}

impl Context<'_> {
    /// The voids of one cutting statement, in these coordinates and for the
    /// inputs that are here.
    pub(super) fn cutter(&mut self, b: &mut Builder, scope: &mut flow::Scope<'_>, op: &str, rest: &str) -> Result<Vec<Value>> {
        let frame = scope.offsets.last().cloned().ok_or("coordinate stack")?;
        let values = operands(b, rest, &mut scope.buffer)?;
        if scope.role == "2DSC" { Ok(Vec::new()) } else { self.cut_shapes(b, frame, op, values, false) }
    }

    /// A hole of its own that a door or a window cuts through its wall, or a niche into it.
    pub(super) fn wall_cut(&mut self, b: &mut Builder, scope: &mut flow::Scope<'_>, niche: bool, rest: &str) -> Result<()> {
        let frame = scope.offsets.last().cloned().ok_or("coordinate stack")?;
        let mut values = operands(b, rest, &mut scope.buffer)?;
        if scope.role == "2DSC" {
            return Ok(());
        }
        if !niche && values.len() > 2 {
            // It says nothing of how far it goes.
            values.insert(2, "0".into());
        }
        let op = if niche { "cutform" } else { "cutpolya" };
        for mut void in self.cut_shapes(b, frame, op, values, true)? {
            if let (Some(active), Some(raw)) = (b.vars.get(EXPLICIT_RESOL), b.vars.get(RESOL))
                && active != "0"
                && let Some(sides) = void.get("circle_segments")
                && void.get("top").is_none()
                && void.get("sketch").and_then(Value::as_array).is_some_and(|lines| lines.iter().any(|line| !line["turn"].is_null()))
            {
                // A conditional directive can leave a joined expression for
                // each field. Never infer the active branch from the count.
                // A clamped or fractional count is not an explicit resolution.
                let choice = if let Some(bounded) = sides.as_str() {
                    json!(b.shared.keep(format!("if(({raw})=({bounded}),{active},0)"))?)
                } else if active == "1" {
                    json!(1.)
                } else {
                    json!(active)
                };
                void["nearest_arc_segments"] = choice;
            }
            // Recesses in the two faces can have the same curved top
            // as a through opening. Bound each before applying its guard.
            arch_sill(b, &mut void)?;
            let guard = std::mem::replace(&mut b.guard, void["visible"].as_str().map(str::to_owned));
            let pushed = b.push("forms", void);
            b.guard = guard;
            pushed?;
        }
        Ok(())
    }

    fn wall_limits(void: &mut Value) {
        // One without an end goes through the wall, however thick that is.
        if void["reach"].take() != Value::Null {
            let [from, to] = crate::convert::host::through();
            let square = void["plane"] == "xz" && void["transforms"].is_null();
            let given = ["from", "to"].map(|key| void[key].as_str().map(str::to_owned));
            for (k, key, wall, far, past, step) in [(0, "from", from, "-10000", "min", "-"), (1, "to", to, "10000", "max", "+")] {
                if given[k].is_some() {
                    continue;
                }
                void[key] = match &given[1 - k] {
                    // One that starts beyond the wall still has a length, and cuts nothing.
                    Some(end) if square && end.len() < LONGEST => json!(format!("{past}({wall}, ({end}) {step} 1)")),
                    _ => json!(if square { wall } else { far }),
                };
            }
        }
        void["cuts"] = json!("host");
        if let Some(fields) = void.as_object_mut() {
            fields.retain(|_, value| !value.is_null());
        }
    }

    /// With one intercept zero the plane moves along a local axis. Its
    /// normal changes sign across the origin. At exactly zero it is the XY
    /// plane instead. Use unit intercepts for direction only, so no division
    /// by a moving length or interpolation of a plane basis is necessary.
    fn sliding_plane(&mut self, b: &Builder, frame: &Frame, axis: usize, intercept: &str) -> Result<Vec<Value>> {
        let d = b.shared.keep(intercept.to_owned())?;
        let positive = format!("({d})>(0)");
        let negative = format!("({d})<(0)");
        // Equality has a tolerance. Use the complement of both strict
        // tests to give even very small distances a single active cutter.
        let zero = format!("not(or({positive},{negative}))");
        let mut tools = Vec::new();
        for (sign, test) in [(1., positive), (-1., negative), (0., zero)] {
            let mut offsets = [0.; 2];
            offsets[axis] = sign;
            let (_, directions) = crossing(&offsets, false)?;
            let mut origin = frame.clone();
            if sign != 0. {
                let mut local = ["0".to_owned(), "0".to_owned()];
                local[axis] = mm(&d);
                origin.at = frame.point(&local[0], &local[1], "0");
            }
            let plane = origin.on_plane([0.; 3], directions)?;
            let mut tool = self.taking(b, plane.void(json!({}), [Some("0".into()), None])?);
            tool["visible"] = json!(flow::guard(&b.shared, &b.guard, &test)?);
            tools.push(tool);
        }
        Ok(tools)
    }

    /// A cut can switch between a prism and a taper. Keep the methods
    /// separate: two different profiles need not represent the same opening
    /// even where both have the same limits.
    fn cut_shapes(&mut self, b: &mut Builder, frame: Frame, op: &str, values: Vec<String>, host: bool) -> Result<Vec<Value>> {
        if op == "cutplane"
            && let [x, y] = values.as_slice()
        {
            for (axis, d, other) in [(0, x, y), (1, y, x)] {
                if number(other) == Ok(0.) && number(d).is_err() && settled(&b.shared, &b.guard, d).is_none() {
                    return self.sliding_plane(b, &frame, axis, d);
                }
            }
        }
        if let Some(shape) = &b.shape
            && matches!(op, "cutform" | "cutform{2}")
            && values.len() >= 7
        {
            for operand in [&values[2], &values[1]] {
                b.fixed::<i32>(operand, "variable cutting shape").inspect_err(|_| shape.record(b, operand))?;
            }
        }
        let dynamic = matches!(op, "cutform" | "cutform{2}")
            && values.len() >= 7
            && number(&values[1]).is_err()
            && settled(&b.shared, &b.guard, &values[1]).is_none();
        let Some(methods) = dynamic.then(|| cells::whole(b, &values[1])).flatten() else {
            return self.cut_extents(b, frame, op, values, host);
        };
        if methods.is_empty() || methods.iter().any(|method| !(1..=3).contains(method)) {
            b.need(&values[1]);
            return Err("invalid cutting shape".into());
        }
        let mut tools = Vec::new();
        for &method in &methods {
            b.step()?;
            let test = expr::equal(b, &values[1], method)?;
            if test == "0" {
                continue;
            }
            let mut arm = values.clone();
            arm[1] = method.to_string();
            Self::cut_direction(b, &values[1], method, &mut arm[3..7])?;
            let own = (methods.len() > 1 && test != "1").then_some(test);
            let active = both(&b.shared, &b.guard, &own)?;
            // A vertical direction can reverse. The script proves it is not
            // too short. Read Z through a numeric local so the model checks
            // its upper limit (MAX_COORD, 1e9) before selecting either sign.
            let directions = if method == 1
                && arm[3] == "0"
                && arm[4] == "0"
                && number(&arm[5]).is_err()
                && b.shared.on
                && b.guard.as_deref().is_some_and(|guard| long_enough(&b.shared.list.borrow(), guard, &values[3], &values[5], &mut 64))
            {
                let z = b.shared.named(arm[5].clone(), 0)?;
                let mut down = arm.clone();
                down[5] = "-1".into();
                arm[5] = "1".into();
                vec![(Some(format!("({z})<(0)")), down), (Some(format!("({z})>(0)")), arm)]
            } else {
                vec![(None, arm)]
            };
            for (sign, direction) in directions {
                b.step()?;
                let guard = both(&b.shared, &active, &sign)?;
                let outer = std::mem::replace(&mut b.guard, guard);
                let shapes = self.cut_extents(b, frame.clone(), op, direction, host);
                b.guard = outer;
                tools.extend(shapes.inspect_err(|_| b.need(&values[1]))?);
            }
        }
        Ok(tools)
    }

    /// The same IF often gives the prism a fixed direction and the taper a
    /// moving tip. Specialise only an identical test with distinct method
    /// constants. An unrelated direction must still pass the ordinary checks.
    fn cut_direction(b: &Builder, selector: &str, method: i64, way: &mut [String]) -> Result<()> {
        fn choice<'a>(names: &'a [(String, String)], text: &'a str) -> Option<[&'a str; 3]> {
            arguments(cut_value(names, text).strip_prefix("if(")?.strip_suffix(')')?).ok()?.try_into().ok()
        }
        let names = b.shared.list.borrow();
        let Some([test, a, c]) = choice(&names, selector) else { return Ok(()) };
        let (Ok(a), Ok(c)) = (a.parse::<i64>(), c.parse::<i64>()) else { return Ok(()) };
        if a == c || method != a && method != c {
            return Ok(());
        }
        for item in way {
            // A mirrored offset can be the negation of the chosen value.
            let (inner, negative) = match algebra::sides(cut_value(&names, item)) {
                Some(("0", "-", inner)) => (inner, true),
                _ => (item.as_str(), false),
            };
            if let Some([own, yes, no]) = choice(&names, inner)
                && own == test
            {
                let value = if method == a { yes } else { no };
                *item = if negative { expr::combine("0", "-", value)? } else { value.to_owned() };
            }
        }
        Ok(())
    }

    /// The direction of a vertical vector is its sign only where its length
    /// stays inside the same limits as Frame::lean for every input in the arm.
    fn vertical(b: &Builder, z: &str) -> Option<f64> {
        let between = |min: &str, max: &str| {
            let test = format!("and(({z})>=({min}),({z})<=({max}))");
            settled(&b.shared, &b.guard, &test) == Some(1.)
        };
        if between("-1000000000", "-0.000000001") { Some(-1.) } else { between("0.000000001", "1000000000").then_some(1.) }
    }

    /// For a prismatic cut the status may select the extent alone. Keep the
    /// exact formula as the discriminator, even when its terms are correlated.
    fn cut_extents(&mut self, b: &mut Builder, frame: Frame, op: &str, mut values: Vec<String>, host: bool) -> Result<Vec<Value>> {
        // A direction scaled up to reach the wall can have a proven minimum
        // length but no finite upper bound in the script. Its magnitude does
        // not affect the sweep. Keep it as a numeric local so the evaluator
        // still checks the same maximum as Frame::lean, in the active arm.
        if matches!(op, "cutform" | "cutform{2}")
            && b.shared.on
            && values.len() >= 7
            && values[1] == "1"
            && number(&values[5]).is_err()
            && (values[3] != "0" || values[4] != "0" || Self::vertical(b, &values[5]).is_none())
            && let Some(axis) = sweep_axis(&b.shared, &values[3..6])
        {
            let z = &values[5];
            for (bound, sign, direction) in [("<=(-0.000000001)", "<", -1.), (">=(0.000000001)", ">", 1.)] {
                if settled(&b.shared, &b.guard, &format!("({z}){bound}")) == Some(1.) {
                    let length = axis[0].hypot(axis[1]).hypot(1.);
                    let local = b.shared.named(expr::combine(z, "*", &length.to_string())?, 0)?;
                    let guard = both(&b.shared, &b.guard, &Some(format!("({local}){sign}(0)")))?;
                    for (to, component) in values[3..6].iter_mut().zip(axis) {
                        *to = (component * direction).to_string();
                    }
                    let outer = std::mem::replace(&mut b.guard, guard);
                    let shapes = self.cut_extents(b, frame, op, values, host);
                    b.guard = outer;
                    return shapes;
                }
            }
        }
        let dynamic = matches!(op, "cutform" | "cutform{2}")
            && values.len() >= 7
            && number(&values[2]).is_err()
            && settled(&b.shared, &b.guard, &values[2]).is_none()
            && b.fixed::<i32>(&values[1], "dynamic cutting shape")? == 1;
        let Some(codes) = dynamic.then(|| cut_statuses(b, &values[2])).flatten() else {
            let mut shape = self.cutting(b, frame, op, &values, host)?;
            if host && let Some(void) = &mut shape {
                Self::wall_limits(void);
            }
            return Ok(shape.into_iter().collect());
        };
        let first = *codes.first().ok_or("dynamic cutting shape")?;
        let status = std::mem::take(&mut values[2]);
        let unsupported = |why: &str| {
            b.need(&status);
            why.to_owned()
        };
        // j4 and j5 give finite, half-infinite and infinite cuts. j6 is
        // intersection, only on CUTFORM. j9 changes the vertex record size.
        if codes.iter().any(|&code| code & !i64::from(CUT_STATUS) != 0 || code & i64::from(EXTENT) == 8) {
            return Err(unsupported("unsupported cutting status"));
        }
        if host && codes.iter().any(|&code| code & i64::from(INTERSECTION) != 0) {
            return Err(unsupported("unsupported wall niche intersection"));
        }
        if codes.iter().any(|&code| (code ^ first) & !i64::from(EXTENT) != 0) {
            return Err(unsupported("dynamic cutting attributes"));
        }
        // At most three extents. A zero finite depth produces no tool in its
        // own arm, so do not make a surviving arm unconditional in that case.
        let mut tools = Vec::new();
        for &code in &codes {
            b.step()?;
            values[2] = code.to_string();
            if let Some(mut void) = self.cutting(b, frame.clone(), op, &values, host)? {
                if host {
                    Self::wall_limits(&mut void);
                }
                tools.push((expr::equal(b, &status, code)?, void));
            }
        }
        if host
            && tools.len() == codes.len()
            && let Some(void) = Self::one_niche(b, &tools)?
        {
            return Ok(vec![void]);
        }
        tools
            .into_iter()
            .map(|(test, mut void)| {
                if codes.len() > 1 {
                    void["visible"] = json!(both(&b.shared, &b.guard, &Some(test))?);
                }
                Ok(void)
            })
            .collect()
    }

    /// If all statuses give the same niche except for its bounds, keep one
    /// profile. The wall need not invent a default hole for the other arms.
    fn one_niche(b: &Builder, tools: &[(String, Value)]) -> Result<Option<Value>> {
        let Some(((_, last), rest)) = tools.split_last() else { return Ok(None) };
        let mut merged = last.clone();
        for (test, other) in rest.iter().rev() {
            let mut same = other.clone();
            for key in ["from", "to"] {
                same[key] = merged[key].clone();
            }
            if same != merged {
                return Ok(None);
            }
            for key in ["from", "to"] {
                if other[key] != merged[key] {
                    let (Some(a), Some(c)) = (other[key].as_str(), merged[key].as_str()) else { return Ok(None) };
                    merged[key] = json!(b.shared.keep(format!("if({test},{a},{c})"))?);
                }
            }
        }
        Ok(Some(merged))
    }

    fn cutting(&mut self, b: &mut Builder, mut frame: Frame, op: &str, values: &[String], host: bool) -> Result<Option<Value>> {
        let void = match op {
            "cutplane" | "cutplane{2}" | "cutplane{3}" => {
                let (fields, side) = match values {
                    [_, _] if op == "cutplane{2}" => (&values[..1], None),
                    [x @ .., side] if x.len() == 3 => (x, Some(side)),
                    // The first form of the statement forgets the side once it is given a status.
                    [x @ .., side, _] if x.len() == 3 => (x, (op == "cutplane{3}").then_some(side)),
                    fields if fields.len() < 4 => (fields, None),
                    _ => return Err("invalid cutting plane".into()),
                };
                if fields.len() < 2 {
                    if let [angle] = fields {
                        frame.model_transform("rotx", std::slice::from_ref(angle))?;
                    }
                    frame = frame.on_plane([0.; 3], frame::LEVEL)?;
                } else {
                    let fixed = |v: &String| b.fixed::<f64>(v, "dynamic cutting plane");
                    let below = side.map(fixed).transpose()?.is_some_and(|side| side != 0.);
                    let (at, axes) = crossing(&fields.iter().map(fixed).collect::<Result<Vec<_>>>()?, below)?;
                    frame = frame.on_plane(at, axes)?;
                }
                frame.void(json!({}), [Some("0".into()), None])?
            }
            "cutpoly" | "cutpolya" | "cutform" | "cutform{2}" => {
                let start = match op {
                    "cutpoly" => 1,
                    "cutpolya" => 3,
                    _ => 7,
                };
                let n = b.fixed::<usize>(values.first().ok_or("missing vertex count")?, "dynamic vertex count")?;
                if !(2..=128).contains(&n) || values.len() < start {
                    return Err("invalid cutting shape".into());
                }
                let whole = |v: &String, why: &str| b.fixed::<i32>(v, why);
                let status = if start == 7 { whole(&values[2], "dynamic cutting shape")? } else { EXTENT };
                if host && status & INTERSECTION != 0 {
                    return Err("unsupported wall niche intersection".into());
                }
                if status & HIDDEN_EDGES != 0 {
                    self.warn("cut edge visibility requires mapping");
                }
                if status & SIDE_MATERIALS != 0 {
                    self.warn("cut side materials require mapping");
                }
                let method = if start == 7 { whole(&values[1], "dynamic cutting shape")? } else { 1 };
                if !(1..=3).contains(&method) {
                    return Err("invalid cutting shape".into());
                }
                let stride = match op {
                    "cutpoly" => 2,
                    _ if status & SIDE_MATERIALS != 0 => 4,
                    _ => 3,
                };
                let (rows, after) = values[start..].split_at_checked(n * stride).ok_or("invalid cutting shape")?;
                let way = match (op, after) {
                    (_, []) if method != 1 => None,
                    (_, []) if start == 7 => Some(&values[3..6]),
                    (_, _) if start == 7 => return Err("invalid cutting shape".into()),
                    (_, []) => None,
                    (_, way @ [_, _, _]) => Some(way),
                    _ => return Err("invalid cutting shape".into()),
                };
                if let Some(way) = way {
                    let fixed = |v: &str| b.fixed::<f64>(v, "dynamic cutting direction");
                    let [x, y, z] = way else { return Err("invalid cutting direction".into()) };
                    let (x, y) = (fixed(x)?, fixed(y)?);
                    let axis = (start == 7 && x == 0. && y == 0. && number(z).is_err()).then(|| Self::vertical(b, z)).flatten();
                    frame.lean([x, y, axis.map_or_else(|| fixed(z), Ok)?])?;
                }
                // How far it goes along its direction: a polygon's cut has no
                // end, and may start at some distance.
                let start_at = match values.get(2).filter(|_| op == "cutpolya").map(|at| (at, number(at))) {
                    None | Some((_, Ok(0.))) => None,
                    Some((at, Ok(_))) => Some(mm(at)),
                    // Nought is no start at all: from so far back that nothing reaches it.
                    Some((at, Err(_))) => Some(b.shared.keep(format!("if(({at})=(0),-100000,({at})*1000)"))?),
                };
                let mut rows: Vec<String> = rows.chunks_exact(stride).flat_map(|row| &row[..stride.min(3)]).cloned().collect();
                // Bit 5 says which edges of the cut show their line.
                for status in rows.iter_mut().skip(2).step_by(3).filter(|_| start == 7) {
                    if let Ok(flag) = status.parse::<i32>()
                        && flag >= 0
                        && (flag % 100) & 16 != 0
                    {
                        *status = (flag - 16).to_string();
                    }
                }
                if method != 1 {
                    let mut outline = self.outline(b, &mut Frame::default(), &rows, stride.min(3), false)?.filled()?;
                    // A circle is two halves of itself.
                    if let Some(([x, y], r)) = outline.circles.pop() {
                        let side = |sign: f64| -> Result<[String; 2]> { Ok([b.shared.keep(add(&x, &frame::scale(&r, sign)))?, y.clone()]) };
                        let ends: [[String; 2]; 2] = [side(1.)?, side(-1.)?];
                        let turns = BTreeMap::from([(0, json!(180)), (1, json!(180))]);
                        outline.rings.push((vec![ends[0].clone(), ends[1].clone(), ends[0].clone()], turns));
                    }
                    // Arcs stay arcs on the way to a point, and not on the way to an edge.
                    let ring = outline.rings.pop().filter(|(_, turns)| method == 2 || turns.is_empty());
                    let Some(ring) = ring.filter(|_| outline.is_empty()) else {
                        return Err("tapered cutting shape".into());
                    };
                    // The other way from its end it has none: far enough to come out of any wall.
                    let back =
                        (status & 16 != 0).then(|| b.vars.get("wall_thickness").map_or_else(|| "10".to_owned(), |wall| add("1", wall)));
                    // Without an end it goes as far as it narrows.
                    let mut tip = values[3..7].to_vec();
                    if status & 8 != 0 {
                        tip[3] = "0".into();
                    }
                    let mut form = tapered(b, &ring, method == 2, &tip, back.as_deref())?;
                    frame.hold(&mut form)?;
                    if status & INTERSECTION != 0 {
                        form["inside"] = json!(true);
                    }
                    return Ok(Some(self.taking(b, form)));
                }
                let form = self.outline(b, &mut frame, &rows, stride.min(3), false)?.filled()?.sketch(&frame, frame::sides(b))?;
                let depth = values.get(6).map(|d| mm(d));
                let mut void = match (status & EXTENT, depth) {
                    (0, Some(depth)) => {
                        if number(&depth) == Ok(0.) {
                            return Ok(None);
                        }
                        frame.sweep(form, &depth)?
                    }
                    (16, depth @ Some(_)) => frame.void(form, [None, depth])?,
                    (EXTENT, _) => frame.void(form, [start_at, None])?,
                    _ => return Err("unsupported cutting extent".into()),
                };
                if status & INTERSECTION != 0 {
                    void["inside"] = json!(true);
                }
                void
            }
            _ => return Err(format!("unsupported {}", short(op))),
        };
        Ok(Some(self.taking(b, void)))
    }

    /// A body as a void that takes the solids of its cut, for the inputs that are here.
    fn taking(&mut self, b: &Builder, mut void: Value) -> Value {
        void["void"] = json!(true);
        void["cuts"] = json!("forms");
        if let Some(test) = &b.guard {
            void["visible"] = json!(test);
        }
        self.warn("cut face attributes require mapping");
        void
    }

    /// A cylinder or a cone whose ends lean on its axis by `angles`: one that
    /// reaches past both, less what lies beyond their planes.
    pub(super) fn leaning(&mut self, b: &mut Builder, frame: &Frame, height: &str, radii: [&str; 2], angles: [&str; 2]) -> Result<()> {
        // How much wider it gets with each step up, and at each end how far past it the leaning plane meets the side.
        let slope = match (radii.map(number), number(height)) {
            _ if radii[0] == radii[1] => "0".to_owned(),
            ([Ok(low), Ok(high)], Ok(height)) if height != 0. => ((high - low) / height).to_string(),
            _ => b.shared.keep(format!("(({})-({}))/({height})", radii[1], radii[0]))?,
        };
        let mut over = Vec::new();
        for (angle, (radius, sign)) in angles.into_iter().zip(radii.into_iter().zip([1., -1.])) {
            let lean = match number(angle) {
                Ok(a) if a > 0. && a < 180. => (90. - a).to_radians().tan().abs().to_string(),
                Ok(_) => return Err("invalid cone end".into()),
                Err(_) => format!("abs(tan(90-({angle})))"),
            };
            let straight = frame::product(radius, &lean);
            over.push(match (number(&slope), number(&lean)) {
                (Ok(0.), _) => straight,
                (Ok(slope), Ok(lean)) if 1. + sign * slope * lean <= 1e-6 => return Err("cone cut along its side".into()),
                (Ok(slope), Ok(lean)) => frame::scale(&straight, 1. / (1. + sign * slope * lean)),
                _ => b.shared.keep(format!("({straight})/max(0.001,1+({sign})*({slope})*({lean}))"))?,
            });
        }
        let wide = |radius: &str, by: &str, sign: f64| match (number(radius), number(&slope), number(by)) {
            (_, Ok(0.), _) => radius.to_owned(),
            (Ok(radius), Ok(slope), Ok(by)) => (radius + sign * slope * by).max(0.).to_string(),
            _ => format!("max(0,({radius})+({sign})*({slope})*({by}))"),
        };
        let ends = [wide(radii[0], &over[0], -1.), wide(radii[1], &over[1], 1.)];
        let start = b.data["forms"].as_array().ok_or("missing forms")?.len();
        let mut below = frame.clone();
        below.at = frame.point("0", "0", &frame::scale(&over[0], -1.));
        let whole = limited(add(&add(&over[0], height), &over[1]))?;
        if radii[0] == radii[1] {
            below.cylinder(b, &whole, radii[0])?;
        } else {
            below.cone(b, &whole, [&ends[0], &ends[1]])?;
        }
        let mut voids = Vec::new();
        for (at, angle, side) in [("0", angles[0], -1.), (height, angles[1], 1.)] {
            let lean = number(angle).map_or_else(|_| add(angle, "-90"), |a| (a - 90.).to_string());
            if lean == "0" {
                continue;
            }
            let mut end = frame.clone();
            end.at = frame.point("0", "0", at);
            end.model_transform("roty", &[lean])?;
            let end = end.on_plane([0.; 3], [[1., 0., 0.], [0., 1., 0.], [0., 0., side]])?;
            let mut void = end.void(json!({}), [Some("0".into()), None])?;
            void["void"] = json!(true);
            void["cuts"] = json!("forms");
            voids.push(Tool { start, void });
        }
        Cut::of(b, voids).close(b)
    }
}

#[test]
fn profile_rows_nested_cutend_matches_only_a_binary_input() {
    let mut b = Builder::new();
    b.input("Shown", "yesno", json!(true)).unwrap();
    b.input("Code", "integer", json!(1)).unwrap();
    assert!(same_switch(&b, "and(Outer,(Shown)=(1))", "and(Outer,Shown)", 0));
    assert!(same_switch(&b, "Shown", "(1)=(Shown)", 0));
    assert!(!same_switch(&b, "and(Outer,(Shown)=(1))", "and(Other,Shown)", 0));
    assert!(!same_switch(&b, "(Shown)=(0)", "Shown", 0));
    assert!(!same_switch(&b, "(Code)=(1)", "Code", 0));
    b.shared.on = true;
    let selected = b.shared.named("(Shown)*((Code)=(2))".into(), 0).unwrap();
    let explicit = format!("({selected})=(1)");
    assert!(same_switch(&b, &selected, &explicit, 0));
    assert!(same_switch(&b, &format!("not({explicit})"), &format!("not({selected})"), 0));
    assert!(!same_switch(&b, "(Shown)*(Code)", "((Shown)*(Code))=(1)", 0));
    assert!(!same_switch(&b, "(Shown)+(Shown)", "((Shown)+(Shown))=(1)", 0));
    assert!(!binary_switch(&b, &selected, &mut 2));
    b.profile_trial = true;
    let mut cut = Cut::new(&mut b, Vec::new()).unwrap();
    cut.only = Some(format!("and(Outer,{explicit})"));
    b.guard = Some(format!("and(Outer,{selected})"));
    cut.end(&mut b).unwrap();
}
