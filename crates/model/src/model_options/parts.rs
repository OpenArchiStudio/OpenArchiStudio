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
pub struct StairParts {
    pub schematic: bool,
    pub headroom: bool,
    pub ceiling: bool,
    pub runs: bool,
    pub risers: bool,
    pub landings: bool,
    pub supports: bool,
    pub finishes: bool,
    pub path: bool,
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
            finishes: true,
            path: true,
            cut_mark: true,
            numbers: true,
        }
    }
}
impl StairParts {
    /// Same order as the subcategories on a drawing.
    pub fn symbols(self) -> [bool; 9] {
        [self.runs, self.risers, self.landings, self.supports, self.finishes, self.path, self.cut_mark, self.numbers, self.headroom]
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct RailingParts {
    pub detail: PartDetail,
    pub rails: bool,
    pub posts: bool,
    pub balusters: bool,
    pub panels: bool,
}
impl Default for RailingParts {
    fn default() -> Self {
        Self { detail: PartDetail::Full, rails: true, posts: true, balusters: true, panels: true }
    }
}
impl RailingParts {
    pub fn symbols(self) -> [bool; 4] {
        [self.rails, self.posts, self.balusters, self.panels]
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
