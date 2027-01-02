//! Component visibility in plan and the level of detail used when
//! drawing the model, vertical sections and elevations.
use super::{Book, Guid};
use serde::{Deserialize, Serialize};

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Parts {
    pub curtain: CurtainParts,
    pub stair: StairParts,
    pub railing: RailingParts,
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PartDetail {
    #[default]
    Full,
    Simplified,
    Schematic,
    /// Centre lines of curtain frames.
    Axis,
    Hidden,
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct CurtainParts {
    pub frames: PartDetail,
    pub panels: PartDetail,
}
impl CurtainParts {
    pub fn detail(self, kind: crate::curtain::PartKind) -> PartDetail {
        match kind {
            crate::curtain::PartKind::Panel => self.panels,
            crate::curtain::PartKind::Mullion => self.frames,
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct SupportSymbols {
    pub carriage: bool,
    pub stringers: bool,
}

impl Default for SupportSymbols {
    fn default() -> Self {
        Self { carriage: true, stringers: true }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct StairParts {
    pub schematic: bool,
    pub headroom: bool,
    pub ceiling: bool,
    pub runs: bool,
    pub risers: bool,
    pub landings: bool,
    pub supports: bool,
    pub support_symbols: SupportSymbols,
    pub finishes: bool,
    pub path: bool,
    pub direction_text: bool,
    pub reflected_path: bool,
    pub reflected_supports: bool,
    pub reflected_support_symbols: SupportSymbols,
    pub cut_mark: bool,
    pub numbers: bool,
}

impl Default for StairParts {
    fn default() -> Self {
        Self {
            schematic: false,
            headroom: false,
            ceiling: false,
            runs: true,
            risers: true,
            landings: true,
            supports: true,
            support_symbols: SupportSymbols::default(),
            finishes: true,
            path: true,
            direction_text: true,
            reflected_path: true,
            reflected_supports: true,
            reflected_support_symbols: SupportSymbols::default(),
            cut_mark: true,
            numbers: true,
        }
    }
}
impl StairParts {
    /// Same order as the subcategories on a drawing.
    pub fn symbols(self) -> [bool; 9] {
        let (supports, path) = if self.ceiling { (self.reflected_supports, self.reflected_path) } else { (self.supports, self.path) };
        [self.runs, self.risers, self.landings, supports, self.finishes, path, self.cut_mark, self.numbers && !self.ceiling, self.headroom]
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct RailingParts {
    pub detail: PartDetail,
    pub top_rail: bool,
    pub handrails: bool,
    pub rails: bool,
    pub posts: bool,
    pub inner_posts: bool,
    pub balusters: bool,
    pub panels: bool,
}
impl Default for RailingParts {
    fn default() -> Self {
        Self {
            detail: PartDetail::Full,
            top_rail: true,
            handrails: true,
            rails: true,
            posts: true,
            inner_posts: true,
            balusters: true,
            panels: true,
        }
    }
}
impl RailingParts {
    pub fn shows(self, symbol: crate::railings::Symbol) -> bool {
        use crate::model::RailRole;
        use crate::railings::Symbol;
        match symbol {
            Symbol::Rail(RailRole::Top) => self.top_rail,
            Symbol::Rail(RailRole::Handrail) => self.handrails,
            Symbol::Rail(RailRole::Intermediate) => self.rails,
            Symbol::Post => self.posts,
            Symbol::InnerPost => self.inner_posts,
            Symbol::Baluster => self.balusters,
            Symbol::Panel => self.panels,
        }
    }
}

impl Book {
    pub fn plan_parts(&self, explicit: Option<Guid>) -> Parts {
        self.parts_of(explicit.or(self.plan))
    }
    pub fn model_parts(&self, explicit: Option<Guid>) -> Parts {
        self.parts_of(explicit.or(self.model))
    }
    fn parts_of(&self, id: Option<Guid>) -> Parts {
        id.and_then(|id| self.sets.get(&id)).map(|set| set.parts).unwrap_or_default()
    }
}
