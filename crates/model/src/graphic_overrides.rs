//! Ordered graphic override rules. Combinations share definitions and never
//! modify the source elements. Drawing assignments are independent of views.

use crate::graphics;
use crate::graphics::Override;
use crate::graphics::PatternFill;
use crate::model::Element;
use crate::model::Guid;
use crate::model::Id;
use crate::model::Model;
use crate::render::Prim;
use crate::render::Rgb;
use serde::Deserialize;
use serde::Serialize;
use std::collections::BTreeMap;
use std::collections::BTreeSet;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Catalogue {
    pub rules: BTreeMap<u32, Rule>,
    pub combinations: BTreeMap<u32, Combination>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Book {
    pub catalogue: Catalogue,
    /// Absent on a drawing means inherit. Zero means no overrides, even
    /// if the drawing's source view has a combination.
    pub assigned: BTreeMap<Guid, u32>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub drawing_filters: BTreeMap<Guid, String>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub element_filters: BTreeMap<Guid, String>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub zone_types: BTreeMap<String, ZoneType>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Combination {
    pub name: String,
    pub rules: Vec<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<Guid>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "by", content = "value", deny_unknown_fields)]
pub enum Test {
    Category(String),
    Layer(u32),
    Story(Guid),
    Element(Guid),
    Status(crate::phasing::Status),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Criterion {
    pub test: Test,
    #[serde(default)]
    pub exclude: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Ink {
    Pen(i16),
    Color([u8; 3]),
    Category,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Scope {
    pub cut: bool,
    pub cover: bool,
    pub drafting: bool,
}

impl Default for Scope {
    fn default() -> Self {
        Self { cut: true, cover: true, drafting: true }
    }
}

impl Scope {
    pub fn applies(&self, cut: bool, drafting: bool) -> bool {
        if drafting {
            self.drafting
        } else if cut {
            self.cut
        } else {
            self.cover
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Rule {
    pub name: String,
    pub criteria: Vec<Criterion>,
    pub any: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub properties: Option<graphics::ViewFilter>,
    pub line: Option<String>,
    pub pen: Option<Ink>,
    pub color_only: bool,
    pub pattern: Option<String>,
    pub pattern_scope: Scope,
    pub foreground: Option<Ink>,
    pub foreground_scope: Scope,
    pub background: Option<Ink>,
    pub background_scope: Scope,
    pub surface: Option<String>,
    pub surface_scope: Scope,
    pub hide_contours: bool,
    pub contour_scope: Scope,
    pub hide_dividers: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<Guid>,
    /// An unsupported criterion must not match the entire model.
    pub inactive: bool,
    pub renovation: bool,
}

/// Source category attributes beyond the native room type's display colour.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ZoneType {
    pub source: Guid,
    pub index: u32,
    pub code: String,
    pub file: String,
    pub stamp: String,
    pub main: Guid,
    pub revision: Guid,
}

impl Book {
    pub fn is_empty(&self) -> bool {
        self.element_filters.is_empty()
            && self.drawing_filters.is_empty()
            && self.zone_types.is_empty()
            && self.assigned.is_empty()
            && self.catalogue.rules.is_empty()
            && self.catalogue.combinations.is_empty()
    }
    pub fn validate(&self) -> Result<(), String> {
        let c = &self.catalogue;
        let mut names = BTreeSet::new();
        let unique = |names: &mut BTreeSet<String>, s: &str| {
            !s.trim().is_empty() && s.len() <= 1024 && !s.contains(['\n', '\r']) && names.insert(s.trim().to_lowercase())
        };
        for (&k, r) in &c.rules {
            if k == 0
                || !unique(&mut names, &r.name)
                || r.criteria.len() > 64
                || r.properties.as_ref().is_some_and(|p| p.rules.len() > crate::schedule::MAX_FIELDS || p.categories.len() > 64)
            {
                return Err("A graphic rule needs a unique name and up to 64 criteria".into());
            }
            for (ink, min) in [(r.pen, 1), (r.foreground, 1), (r.background, -1)] {
                if let Some(Ink::Pen(v)) = ink
                    && !(min..=255).contains(&v)
                {
                    return Err("Invalid graphic override pen".into());
                }
            }
        }
        names.clear();
        for (&k, s) in &c.combinations {
            let mut used = BTreeSet::new();
            if (k == 0 && !s.rules.is_empty())
                || !unique(&mut names, &s.name)
                || s.rules.len() > 256
                || s.rules.iter().any(|key| !c.rules.contains_key(key) || !used.insert(key))
            {
                return Err("A combination needs a unique name and distinct existing rules".into());
            }
        }
        if self.assigned.values().any(|k| *k != 0 && !c.combinations.contains_key(k)) {
            return Err("A graphic override combination is still in use".into());
        }
        Ok(())
    }
}

impl Rule {
    pub fn renovation_status(&self) -> Option<crate::phasing::Status> {
        if self.renovation
            && let [Criterion { test: Test::Status(s), exclude: false }] = self.criteria.as_slice()
        {
            Some(*s)
        } else {
            None
        }
    }
    fn matches(&self, m: &Model, key: Guid, id: Id, e: &Element, properties: Option<&BTreeSet<Id>>) -> bool {
        if self.inactive {
            return false;
        }
        let check = |c: &Criterion| {
            let yes = match &c.test {
                Test::Category(v) => e.category() == v || graphics::category_of(m, e) == v,
                Test::Layer(k) => m.project_layer(id) == *k,
                Test::Story(k) => m.plan_home(id, None) == Some(*k),
                Test::Element(key) => m.guid(id) == *key,
                Test::Status(s) => {
                    let view = match m.elements.get(key) {
                        Some(Element::Viewport(v)) => v.view,
                        _ => key,
                    };
                    let at = graphics::graphics_of(m, view)
                        .and_then(|g| g.phase.as_deref())
                        .and_then(|n| crate::phasing::index(m, n))
                        .unwrap_or(m.phases.len().saturating_sub(1));
                    if self.renovation && e.params().is_none() {
                        *s == crate::phasing::Status::Existing
                    } else {
                        crate::phasing::status(m, e, at) == Some(*s)
                    }
                }
            };
            yes != c.exclude
        };
        if self.any && (!self.criteria.is_empty() || properties.is_some()) {
            self.criteria.iter().any(check) || properties.is_some_and(|ids| ids.contains(&id))
        } else {
            self.criteria.iter().all(check) && properties.is_none_or(|ids| ids.contains(&id))
        }
    }
}

impl Model {
    pub fn copy_graphic_assignments(&mut self, source: Guid, copy: Id) {
        let target = self.guid(copy);
        if let Some(key) = self.project_layers.overrides.assigned.get(&source).copied() {
            self.project_layers.overrides.assigned.insert(target, key);
        }
        if let Some(name) = self.project_layers.overrides.drawing_filters.get(&source).cloned() {
            self.project_layers.overrides.drawing_filters.insert(target, name);
        }
        if let Some(key) = self.pen_sets.assigned.get(&source).copied() {
            self.pen_sets.assigned.insert(target, key);
        }
    }
    pub fn graphic_combination(&self, key: Guid) -> u32 {
        let a = &self.project_layers.overrides.assigned;
        a.get(&key)
            .copied()
            .or_else(|| match self.elements.get(key) {
                Some(Element::Viewport(v)) => a.get(&v.view).copied(),
                _ => None,
            })
            .unwrap_or(0)
    }
    pub fn graphic_rules(&self, key: Guid) -> Vec<Prepared<'_>> {
        let c = &self.project_layers.overrides.catalogue;
        let filter = self.renovation_for(key).filter(|f| f.renovation.is_some());
        // Per-attribute priority belongs to explicit combination rules. A
        // renovation style supplies attributes the combination leaves alone.
        let regular = c
            .combinations
            .get(&self.graphic_combination(key))
            .into_iter()
            .flat_map(|combo| &combo.rules)
            .filter_map(|k| c.rules.get(k))
            .filter(|r| !r.renovation)
            .map(|rule| (rule, 0));
        let phase = c.rules.values().filter_map(|r| {
            let f = filter?;
            let s = r.renovation_status()?;
            (f.of(s) == crate::phasing::Presentation::Overridden).then_some((r, f.flags(s)))
        });
        regular
            .chain(phase)
            .filter(|(r, _)| !r.inactive)
            .map(|(rule, flags)| Prepared { rule, flags, properties: rule.properties.as_ref().map(|filter| filter.matching(self)) })
            .collect()
    }
}

/// Evaluate schedule fields once per view, never per stroke.
pub struct Prepared<'a> {
    rule: &'a Rule,
    flags: u16,
    properties: Option<BTreeSet<Id>>,
}

impl<'a> Prepared<'a> {
    pub fn pick(&self, m: &Model, key: Guid, id: Id, e: &Element) -> Option<&'a Rule> {
        if self.flags & crate::renovation::KEEP_NOTES != 0 && matches!(e, Element::Dimension(_) | Element::Tag(_) | Element::Text(_))
            || self.flags & crate::renovation::KEEP_DRAFTING != 0 && matches!(e, Element::DetailLine(_) | Element::FilledRegion(_))
        {
            return None;
        }
        self.rule.matches(m, key, id, e, self.properties.as_ref()).then_some(self.rule)
    }
}

impl Ink {
    pub fn rgb(self, m: &Model, key: Guid, e: &Element) -> Option<[u8; 3]> {
        match self {
            Self::Pen(0) => None,
            Self::Pen(-1) => Some([255; 3]),
            Self::Pen(n) => Some(m.pen_sets.sets.get(&m.pen_set(key)).and_then(|s| s.entry(n as u8)).map_or([0; 3], |p| p.rgb)),
            Self::Color(c) => Some(c),
            Self::Category => match e {
                Element::Room(r) => m.room_colour(r),
                _ => None,
            },
        }
    }
}

pub(crate) fn styles(m: &Model, key: Guid, mut add: impl FnMut(Id, Override, bool)) {
    let rules = m.graphic_rules(key);
    let extra = m.renovation_for(key).is_some_and(|f| {
        crate::renovation::ORDER.iter().any(|&s| f.flags(s) & (crate::renovation::SOLID | crate::renovation::TRANSPARENT) != 0)
    });
    if rules.is_empty() && !extra {
        return;
    }
    // Uniform patterns include empty and translucent fills. The paper
    // under a hatch and a forced solid cut must both be fully opaque.
    let solid = m.fill_patterns.iter().find(|(_, p)| p.is_solid() && p.opacity() == 255).map(|(n, _)| n);
    for (&id, e) in m.elements.iter() {
        let mut out = Override::default();
        let mut hide = false;
        let drafting = matches!(e, Element::FilledRegion(_));
        let room = matches!(e, Element::Room(_));
        for r in rules.iter().rev().filter_map(|r| r.pick(m, key, id, e)) {
            hide |= r.hide_dividers;
            for (cut, style) in [(false, &mut out.projection), (true, &mut out.cut)] {
                if let Some(ink) = r.pen {
                    style.color = ink.rgb(m, key, e)
                }
                if let Some(s) = &r.surface
                    && r.surface_scope.applies(cut, drafting)
                    && let Some(mat) = m.materials.get(s)
                {
                    style.fill = Some(mat.color);
                }
                let foreground = r.foreground.filter(|_| r.foreground_scope.applies(cut, drafting));
                let background = r.background.filter(|_| r.background_scope.applies(cut, drafting));
                let pattern = r.pattern.as_ref().filter(|_| r.pattern_scope.applies(cut, drafting));
                if let Some(ink) = background {
                    let color = ink.rgb(m, key, e);
                    style.background = Some(PatternFill { pattern: color.and_then(|_| solid.cloned()), color: color.unwrap_or([255; 3]) });
                    if room || pattern.is_none() {
                        style.no_fill = Some(color.is_none());
                        style.fill = color;
                    }
                }
                let original = match e {
                    Element::FilledRegion(r) => m.region_types.get(&r.type_name).map(|t| {
                        (
                            t.foreground.as_ref(),
                            r.foreground_pen.and_then(|n| Ink::Pen(n.into()).rgb(m, key, e)).unwrap_or(t.foreground_color),
                        )
                    }),
                    Element::Room(v) => Some((None, m.room_colour(v).unwrap_or([0; 3]))),
                    _ => None,
                };
                if let Some(n) = pattern.or_else(|| foreground.and_then(|_| original.and_then(|(name, _)| name))) {
                    let color = foreground
                        .and_then(|ink| ink.rgb(m, key, e))
                        .or_else(|| style.foreground.as_ref().map(|f| f.color))
                        .or_else(|| original.map(|(_, c)| c))
                        .unwrap_or([0; 3]);
                    style.foreground = Some(PatternFill { pattern: Some(n.clone()), color });
                    if let Some(p) = m.fill_patterns.get(n) {
                        // Uniform patterns include zero coverage. Only the
                        // background shows then, even on a coloured room.
                        if p.ink_coverage() == Some(0.) {
                            if background == Some(Ink::Pen(0)) {
                                style.fill = None;
                                style.no_fill = Some(true);
                            }
                        } else if p.is_solid() {
                            style.fill = Some(color);
                            style.no_fill = Some(false);
                        }
                    }
                }
            }
        }
        if extra && let Some(g) = graphics::graphics_of(m, key) {
            let flags = m.renovation_flags(&g.resolved(m), e);
            if flags & crate::renovation::TRANSPARENT != 0 {
                out.cut.no_fill = Some(true);
                out.cut.foreground = None;
                out.cut.background = None;
                out.cut.fill = None;
            } else if flags & crate::renovation::SOLID != 0 {
                let color = out.cut.foreground.as_ref().map(|f| f.color).or(out.cut.color).unwrap_or([0; 3]);
                out.cut.no_fill = Some(false);
                out.cut.fill = Some(color);
                out.cut.foreground = Some(PatternFill { color, pattern: solid.cloned() });
            }
        }
        if hide || out != Override::default() {
            add(id, out, hide)
        }
    }
}

pub fn recolour(p: &mut Prim, [r, g, b]: [u8; 3], weight: Option<f32>) {
    match p {
        Prim::Line { color, width, .. } => {
            *color = Rgb(r, g, b);
            if let Some(w) = weight {
                *width = w
            }
        }
        Prim::Fill { color, .. } => *color = Rgb(r, g, b),
        Prim::Text { fallback, .. } => {
            for item in fallback {
                recolour(item, [r, g, b], weight)
            }
        }
        _ => {}
    }
}

#[test]
fn room_zero_coverage_uses_the_view_background_and_keeps_the_category_colour() {
    use crate::fills::FillPattern;
    use crate::geom::P2;
    use crate::model::Room;

    let mut m = Model::new("Site");
    let level = m.guid(100000);
    let room = Room::new(level, P2(120., 340.), "Hall", "1");
    let category = [180, 90, 45];
    m.types.room.entry(room.type_name.clone()).or_default().colour = Some(category);
    let id = m.insert(Element::Room(room.clone()));
    let cover = Scope { cut: false, cover: true, drafting: false };
    let book = &mut m.project_layers.overrides;
    book.assigned.insert(level, 1);
    book.catalogue.combinations.insert(1, Combination { name: "Layout".into(), rules: vec![1], source: None });
    for (coverage, background, shown) in [
        (0., Ink::Pen(0), None),
        (0., Ink::Pen(-1), Some([255; 3])),
        (0., Ink::Category, Some(category)),
        (1., Ink::Pen(0), Some(category)),
    ] {
        m.fill_patterns.insert("Uniform".into(), FillPattern { coverage: Some(coverage), ..Default::default() });
        m.project_layers.overrides.catalogue.rules.insert(
            1,
            Rule {
                name: "Room fill".into(),
                criteria: vec![Criterion { test: Test::Category("room".into()), exclude: false }],
                pattern: Some("Uniform".into()),
                pattern_scope: cover.clone(),
                background: Some(background),
                background_scope: cover.clone(),
                ..Default::default()
            },
        );
        let look = graphics::Look::of(&m, level);
        assert_eq!(look.no_fill(id, false), shown.is_none());
        assert_eq!(look.over(id).unwrap().projection.fill, shown);
        assert!(!look.no_fill(id, true));
        assert_eq!(m.room_colour(&room), Some(category));
    }
}
