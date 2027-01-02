//! Native library objects. An [`ObjectDefinition`] holds inputs, variants, geometry,
//! plan graphics and reusable parts. A placement selects a variant and can override
//! individual inputs. Formulas such as `Width / 2` are evaluated by the same Rust
//! code for the editor, rendering, schedules and export.

use crate::csg;
use crate::font;
use crate::geom::P2;
use crate::model::MAX_COORD;
use crate::model::MAX_TEXT;
use crate::view3d::P3;
use crate::view3d::add;
use crate::view3d::cross;
use crate::view3d::dot;
use crate::view3d::mul;
pub use constraints::DimKind;
pub use constraints::DimRef;
pub use constraints::DimView;
pub use constraints::Extent;
pub use constraints::MAX_DIMENSIONS;
pub use constraints::MAX_SWING;
pub use constraints::ObjectDimension;
pub use constraints::Pivot;
pub use constraints::PivotAt;
pub use constraints::PivotFrom;
pub use constraints::PivotMark;
pub use constraints::PivotPoint;
pub use constraints::Pivoted;
pub use constraints::Spot;
pub use constraints::Unsat;
pub use cutting::Reach;
use kernel::FormKernel;
use kernel::MeshKernel;
pub use nested::Keep;
pub use nested::ObjectPart;
pub use nested::PartPlacement;
pub use openarchistudio_formats::object::*;
use openarchistudio_i18n::msg;
use openarchistudio_i18n::ui_msg;
pub use options::MAX_OMNICLASS;
pub use options::OPTION_KEYS;
pub use options::OmniClass;
pub use origin::PlacedOrigin;
pub use planes::CENTER_FRONT_BACK;
pub use planes::CENTER_LEFT_RIGHT;
pub use planes::DATUMS;
pub use planes::Face;
pub use planes::Frame;
pub use planes::MAX_LINES;
pub use planes::MAX_PLANES;
pub use planes::PlaneRef;
pub use planes::Planes;
pub use planes::REF_LEVEL;
pub use planes::RefLine;
pub use planes::RefPlane;
pub use planes::Reference;
pub use planes::datums;
pub use polyhedron::MAX_CORNERS;
pub use polyhedron::Polyhedron;
pub use polyhedron::face_triangles;
use serde::Deserialize;
use serde::Serialize;
use serde_json::Value;
use std::borrow::Cow;
use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::collections::HashMap;
use std::sync::Arc;
pub use transform::MAX_TRANSFORMS;
pub use transform::Transform;
pub use visibility::Visibility;

pub mod annotation;

mod access;
pub mod array;
mod lettering;
pub use access::{Control, InputRange, InputState};

pub mod bounds;

pub mod catalog;

pub mod choices;

pub mod clipboard;

pub mod constraints;

pub mod cutting;
mod fold;
mod prepared;
pub use prepared::PreparedLocals;

type Expressions<'a, 'b> = (&'b mut HashMap<&'a str, Result<Node, String>>, Option<&'b PreparedLocals>);

pub mod forms;

pub mod grips;

pub mod handles;

mod inscription;

pub mod kernel;

pub mod label_layout;

pub mod lattice;

pub mod nested;

pub mod options;

pub mod origin;

pub mod passed;

pub mod planes;

pub mod polyhedron;

pub mod purge;

pub mod reload;

pub mod select;

pub mod sketch;

pub mod source;

pub mod styles;

pub mod title_block;

pub mod texture;
pub mod transform;

pub mod validate;

pub mod views;

pub mod visibility;

/// What an object is: how IFC names its components; a door or a window is hosted in a wall, which
/// its `Width` and `Height` open.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Category {
    #[default]
    Furniture,
    Casework,
    /// A sanitary fixture: a basin, a WC, a sink, a shower.
    Plumbing,
    /// A floor drain.
    Drain,
    /// An elbow, a tee: what joins pipes, a component with a connector at each end.
    PipeFitting,
    /// A valve, a cleanout.
    PipeAccessory,
    /// A distribution board.
    Equipment,
    /// A power outlet (tomada).
    Outlet,
    /// A light switch (interruptor).
    Switch,
    /// A lightning air terminal (captor).
    AirTerminal,
    /// An earthing electrode (haste de aterramento).
    Earthing,
    /// An earthing inspection box (caixa de inspeção).
    InspectionBox,
    Lighting,
    Generic,
    /// A data outlet (ponto de dados).
    DataOutlet,
    /// A voice outlet (ponto de voz).
    VoiceOutlet,
    /// A patch panel.
    PatchPanel,
    /// A rack.
    Rack,
    Door,
    Window,
    /// A two-dimensional annotation object: lines, fills, text and labels in millimetres, placed on a sheet or a flat
    /// view and never built into the model.
    Annotation,
    /// A title block: a sheet's paper, two-dimensional as an annotation object is, each type a paper (`title_block.rs`).
    #[serde(rename = "title_block")]
    TitleBlock,
}

/// Whether an object's millimetres are its paper's or the model's: what `scale_with_view` chooses.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Space {
    /// A component's: millimetres in the model.
    Model,
    /// An annotation object's: the `scale_with_view` option says which.
    Annotation,
}

impl Category {
    /// The categories a component may be of (a door's or a window's object is placed in a wall), in the order an import reads
    /// them.
    pub const PLACED: [Category; 17] = [
        Category::Furniture,
        Category::Plumbing,
        Category::Drain,
        Category::PipeFitting,
        Category::PipeAccessory,
        Category::Equipment,
        Category::Outlet,
        Category::Switch,
        Category::AirTerminal,
        Category::Earthing,
        Category::InspectionBox,
        Category::Lighting,
        Category::Generic,
        Category::DataOutlet,
        Category::VoiceOutlet,
        Category::PatchPanel,
        Category::Rack,
    ];

    /// Whether a section cuts an object of it, poché where its plane passes through a form: what is built into the
    /// building (a door, a window, casework, equipment, a generic model) is; what stands in a room or on a wall (furniture,
    /// fixtures, devices, light fittings) is shown beyond the line and never cut.
    pub fn cut(self) -> bool {
        matches!(
            self,
            Category::Door
                | Category::Window
                | Category::Casework
                | Category::Generic
                | Category::Equipment
                | Category::Rack
                | Category::PipeFitting
                | Category::PipeAccessory
        )
    }

    /// How IFC writes a component of it: the product's class, its predefined type, and the object type a proxy carries where
    /// the class has no home for it (IFC4 has no lightning protection).
    pub fn ifc(self) -> (&'static str, &'static str, Option<&'static str>) {
        const OPEN: &str = ".NOTDEFINED.";
        match self {
            Category::Furniture | Category::Casework => ("IFCFURNITURE", OPEN, None),
            Category::Plumbing => ("IFCSANITARYTERMINAL", OPEN, None),
            Category::Drain => ("IFCWASTETERMINAL", ".FLOORTRAP.", None),
            Category::PipeFitting => ("IFCPIPEFITTING", OPEN, None),
            Category::PipeAccessory => ("IFCVALVE", OPEN, None),
            Category::Equipment => ("IFCELECTRICDISTRIBUTIONBOARD", ".DISTRIBUTIONBOARD.", None),
            Category::Outlet => ("IFCOUTLET", ".POWEROUTLET.", None),
            Category::Switch => ("IFCSWITCHINGDEVICE", ".TOGGLESWITCH.", None),
            // IFC4 and IFC4X3 have no class for lightning protection: a proxy of an object type a reader can filter on.
            Category::DataOutlet => ("IFCOUTLET", ".DATAOUTLET.", None),
            Category::VoiceOutlet => ("IFCOUTLET", ".TELEPHONEOUTLET.", None),
            Category::PatchPanel => ("IFCCOMMUNICATIONSAPPLIANCE", ".NETWORKAPPLIANCE.", None),
            Category::Rack => ("IFCBUILDINGELEMENTPROXY", ".USERDEFINED.", Some(msg!("Rack"))),
            Category::AirTerminal => ("IFCBUILDINGELEMENTPROXY", ".USERDEFINED.", Some("LightningTerminal")),
            Category::Earthing => ("IFCBUILDINGELEMENTPROXY", ".USERDEFINED.", Some("EarthingRod")),
            Category::InspectionBox => ("IFCBUILDINGELEMENTPROXY", ".USERDEFINED.", Some("InspectionBox")),
            Category::Lighting => ("IFCLIGHTFIXTURE", OPEN, None),
            Category::Generic | Category::Door | Category::Window => ("IFCBUILDINGELEMENTPROXY", OPEN, None),
            // Annotation is no product and never reaches IFC; the empty class says so where a caller asks.
            Category::Annotation | Category::TitleBlock => ("", "", None),
        }
    }

    /// The kinds an object of it may say it is, each with the predefined type IFC writes a component of that kind with, the
    /// category's own where it has none. A kind says which fixture or fitting it is, by the names the sizing commands count
    /// fixtures by (`drain_size`'s and `water_size`'s `wc`, `lav`…), so a WC reaches IFC as a toilet pan, not as a sanitary
    /// terminal of no type. Where two kinds share a predefined type, reading it back gives the first.
    pub fn kinds(self) -> &'static [(&'static str, &'static str)] {
        match self {
            Category::Plumbing => &[
                ("wc", ".TOILETPAN."),
                ("lav", ".WASHHANDBASIN."),
                ("sink", ".SINK."),
                ("laundry", ".SINK."),
                ("shower", ".SHOWER."),
                ("bath", ".BATH."),
                ("bidet", ".BIDET."),
                ("urinal", ".URINAL."),
            ],
            Category::Drain => &[("floor_drain", ".FLOORTRAP."), ("floor_waste", ".FLOORWASTE."), ("roof_drain", ".ROOFDRAIN.")],
            Category::PipeFitting => &[
                ("bend", ".BEND."),
                ("tee", ".JUNCTION."),
                ("cross", ".JUNCTION."),
                ("transition", ".TRANSITION."),
                ("coupling", ".CONNECTOR."),
            ],
            _ => &[],
        }
    }

    /// The kind of it an IFC product of predefined type `predefined` (as the file spells it, without the dots) is, if one is.
    pub fn kind_of(self, predefined: Option<&str>) -> Option<&'static str> {
        let p = predefined?;
        self.kinds().iter().find(|(_, t)| t.trim_matches('.') == p).map(|(k, _)| *k)
    }

    /// Whether a device of it draws or switches a load, so its object should hold a connector that says how much.
    pub fn electrical_device(self) -> bool {
        matches!(self, Category::Lighting | Category::Outlet | Category::Switch)
    }

    /// The classes other tools write a product of it as, besides the one OpenArchiStudio does.
    fn classes(self) -> &'static [&'static str] {
        match self {
            Category::Furniture => &["IFCFURNISHINGELEMENT", "IFCSYSTEMFURNITUREELEMENT"],
            // IFC4.3's board, which OpenArchiStudio writes there too.
            Category::Equipment => &["IFCDISTRIBUTIONBOARD"],
            _ => &[],
        }
    }

    /// Every IFC class a component may be read from.
    pub fn read_classes() -> Vec<&'static str> {
        Category::PLACED.into_iter().flat_map(|c| std::iter::once(c.ifc().0).chain(c.classes().iter().copied())).collect()
    }

    /// The category an IFC product of `class` is, from its predefined type `kind` (as the file spells it, without the dots) and
    /// its object type: the one that names the object type, else the one whose predefined type it is, else the class's first.
    pub fn from_ifc(class: &str, kind: Option<&str>, object_type: Option<&str>) -> Option<Category> {
        Category::PLACED
            .into_iter()
            .filter(|c| {
                let (own, _, object) = c.ifc();
                (own == class || c.classes().contains(&class)) && (object.is_none() || object == object_type)
            })
            .fold(None, |best: Option<(Category, u8)>, c| {
                let (_, predefined, object) = c.ifc();
                let score = 2 * u8::from(object.is_some()) + u8::from(Some(predefined.trim_matches('.')) == kind);
                // Strictly better, so a tie goes to the first.
                if best.is_none_or(|(_, s)| score > s) { Some((c, score)) } else { best }
            })
            .map(|(c, _)| c)
    }

    /// Whether an object of it stands in a wall: a door's or a window's, drawn in the opening's own axes (x along
    /// the wall from the opening's middle, y across it toward the wall's left, z up from its sill).
    pub fn hosted(self) -> bool {
        matches!(self, Category::Door | Category::Window)
    }

    /// The category views and Object Styles know an object of it by: `door` and `window` for the hosted ones, else its
    /// components' ([`crate::graphics::component_category`]).
    pub fn graphics_category(self) -> &'static str {
        match self {
            Category::Door => "door",
            Category::Window => "window",
            Category::Annotation | Category::TitleBlock => "annotation",
            other => crate::graphics::component_category(other).unwrap_or(crate::graphics::COMPONENT),
        }
    }

    /// Whether it is a two-dimensional annotation object rather than a component.
    pub fn is_annotation(self) -> bool {
        self == Category::Annotation
    }

    /// Whether an object of it is two-dimensional on paper, its millimetres the paper's: an annotation object or a title
    /// block. Only an annotation object is placed as a symbol, a heading or a tag.
    pub fn is_paper(self) -> bool {
        matches!(self, Category::Annotation | Category::TitleBlock)
    }
}

/// What a hosted object reads of its wall: the thickness, mm, in formulas.
pub const WALL: &str = "Wall Thickness";

/// A wall as thick as this is assumed where a hosted object is built without one: 200 mm.
pub const DEFAULT_WALL: f64 = 200.0;

/// The wall a door's or a window's `values` stand in: its `Wall Thickness`, else [`DEFAULT_WALL`].
fn wall_of(values: &BTreeMap<String, Val>) -> f64 {
    match values.get(WALL) {
        Some(Val::Number(t)) => *t,
        _ => DEFAULT_WALL,
    }
}

/// The parameters that open a hosted object's wall: its width and its height, and the height of its sill.
pub const WIDTH: &str = msg!("Width");

pub const HEIGHT: &str = msg!("Height");

pub const SILL: &str = ui_msg!("Sill Height");

/// The area an object's host-cutting voids take from its host, as its values hold it, mm²: a straight extrusion's
/// volume over its sweep, as its profile measures. Schedules show it in m², as an area.
pub const OPENING_AREA: &str = msg!("Opening Area");

/// The instance lengths, mm, that move an object's plan symbols off its component's point, in the component's own axes (x along
/// it, y to its left), so they turn with it and y flips when it is mirrored: its forms, connectors and point stay. Only an object
/// that has a parameter by the name is moved by it; the symbol sets give every object both ([`crate::symbol_set`]).
pub const SYMBOL_OFFSET_X: &str = "Symbol Offset X";

pub const SYMBOL_OFFSET_Y: &str = "Symbol Offset Y";

/// How far `values` move an object's plan symbols ([`SYMBOL_OFFSET_X`], [`SYMBOL_OFFSET_Y`]): nothing where it has no such
/// parameter, or one that holds words; an error for a distance past [`MAX_COORD`], as for any of its symbols' points.
pub fn symbol_offset(values: &BTreeMap<String, Val>) -> Result<P2, String> {
    let along = |name: &str| match values.get(name) {
        Some(Val::Number(x)) if x.is_finite() && x.abs() <= MAX_COORD => Ok(*x),
        Some(Val::Number(x)) => Err(format!("`{name}` is {x} mm: give a distance of at most {MAX_COORD} mm either way")),
        _ => Ok(0.0),
    };
    Ok(P2(along(SYMBOL_OFFSET_X)?, along(SYMBOL_OFFSET_Y)?))
}

/// What a parameter holds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    #[default]
    Length,
    Number,
    Angle,
    YesNo,
    Material,
    /// The name of one of the project's line styles; empty, a line without breaks.
    LineStyle,
    /// The name of one of the project's fill patterns; empty, solid.
    FillPattern,
    /// Words, up to [`MAX_TEXT`] characters: no formula reads them, and none works them out.
    Text,
    /// A whole number; a formula's result is rounded half away from zero.
    Integer,
    /// Square millimetres, as a formula over lengths in mm works it out; schedules and labels show m².
    Area,
    /// Cubic millimetres; schedules and labels show m³.
    Volume,
    /// A web address, up to [`MAX_URL`] characters on one line: text, as [`Kind::Text`] is.
    Url,
    /// A part variant from the category named by `of`.
    #[serde(rename = "variant")]
    ObjectVariant,
}

impl Kind {
    /// Whether its values are words (a material's name, text, a URL, an object type), which no formula reads or works out.
    pub fn text(self) -> bool {
        matches!(self, Kind::Text | Kind::Url | Kind::ObjectVariant) || self.entry().is_some()
    }

    /// What of the project's library its values name; none for one whose values are their own.
    pub fn entry(self) -> Option<crate::library::Kind> {
        match self {
            Kind::Material => Some(crate::library::Kind::Material),
            Kind::LineStyle => Some(crate::library::Kind::LineStyle),
            Kind::FillPattern => Some(crate::library::Kind::FillPattern),
            _ => None,
        }
    }

    /// What it holds, as messages say: `a length`, `text`.
    pub fn said(self) -> &'static str {
        match self {
            Kind::Length => "a length",
            Kind::Number => "a number",
            Kind::Angle => "an angle",
            Kind::YesNo => "yes or no",
            Kind::Material => "a material",
            Kind::LineStyle => "a line style",
            Kind::FillPattern => "a fill pattern",
            Kind::Text => "text",
            Kind::Integer => "a whole number",
            Kind::Area => "an area",
            Kind::Volume => "a volume",
            Kind::Url => "a URL",
            Kind::ObjectVariant => "an object type",
        }
    }
}

/// The heading a parameter is listed under, as Revit's "group parameter under" sets it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Group {
    Constraints,
    Construction,
    Dimensions,
    Graphics,
    IdentityData,
    MaterialsAndFinishes,
    Text,
    Visibility,
    Electrical,
    Mechanical,
    Plumbing,
    Structural,
    Data,
    Other,
}

impl Group {
    /// Every group, in the order a palette lists them.
    pub const ALL: [Group; 14] = [
        Group::Constraints,
        Group::Construction,
        Group::Graphics,
        Group::MaterialsAndFinishes,
        Group::Dimensions,
        Group::IdentityData,
        Group::Text,
        Group::Visibility,
        Group::Electrical,
        Group::Mechanical,
        Group::Plumbing,
        Group::Structural,
        Group::Data,
        Group::Other,
    ];

    /// Its heading, in English: an interface translates it.
    pub fn label(self) -> &'static str {
        match self {
            Group::Constraints => ui_msg!("Constraints"),
            Group::Construction => ui_msg!("Construction"),
            Group::Dimensions => ui_msg!("Dimensions"),
            Group::Graphics => ui_msg!("Graphics"),
            Group::IdentityData => ui_msg!("Identity Data"),
            Group::MaterialsAndFinishes => ui_msg!("Materials and Finishes"),
            Group::Text => ui_msg!("Text"),
            Group::Visibility => ui_msg!("Visibility"),
            Group::Electrical => ui_msg!("Electrical"),
            Group::Mechanical => ui_msg!("Mechanical"),
            Group::Plumbing => ui_msg!("Plumbing"),
            Group::Structural => ui_msg!("Structural"),
            Group::Data => ui_msg!("Data"),
            Group::Other => ui_msg!("Other"),
        }
    }
}

impl Group {
    /// Its name in a file and a command, as serde writes it (`identity-data`).
    pub fn key(self) -> &'static str {
        match self {
            Group::Constraints => "constraints",
            Group::Construction => "construction",
            Group::Dimensions => "dimensions",
            Group::Graphics => "graphics",
            Group::IdentityData => "identity-data",
            Group::MaterialsAndFinishes => "materials-and-finishes",
            Group::Text => "text",
            Group::Visibility => "visibility",
            Group::Electrical => "electrical",
            Group::Mechanical => "mechanical",
            Group::Plumbing => "plumbing",
            Group::Structural => "structural",
            Group::Data => "data",
            Group::Other => "other",
        }
    }
}

/// The heading a parameter is listed under: one of Revit's groups, or one of the project's own, as typed. Written as the
/// group's name (`identity-data`) or the heading's words, so a file of 19 reads as it did.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Under {
    Group(Group),
    Own(String),
}

impl Under {
    /// What `text` names: a group by its name or its English heading, in any case, else a heading of the project's own;
    /// none for blank text.
    pub fn read(text: &str) -> Option<Under> {
        let t = text.trim();
        if t.is_empty() {
            return None;
        }
        let group = Group::ALL.into_iter().find(|g| g.key().eq_ignore_ascii_case(t) || g.label().eq_ignore_ascii_case(t));
        Some(group.map_or_else(|| Under::Own(t.to_string()), Under::Group))
    }

    /// Its heading, in English for one of Revit's groups (an interface translates it), as typed for one of the project's.
    pub fn label(&self) -> &str {
        match self {
            Under::Group(g) => g.label(),
            Under::Own(s) => s,
        }
    }

    /// The headings `unders` name, as a palette lists them: Revit's groups in their order, then the project's own by name.
    pub fn listed(unders: impl IntoIterator<Item = Under>) -> Vec<Under> {
        let mut all: Vec<Under> = unders.into_iter().collect();
        all.sort_by_key(|u| match u {
            Under::Group(g) => (Group::ALL.iter().position(|x| x == g).unwrap_or(0), String::new()),
            Under::Own(s) => (Group::ALL.len(), s.to_lowercase()),
        });
        all.dedup();
        all
    }

    /// Whether it is fit to keep: an own heading of one line, up to [`MAX_TEXT`] characters.
    pub fn check(&self, who: &str) -> Result<(), String> {
        match self {
            Under::Own(s) if s.chars().count() > MAX_TEXT || s.contains(['\n', '\r']) => {
                Err(format!("{who}: a heading of its own is one line, up to {MAX_TEXT} characters"))
            }
            _ => Ok(()),
        }
    }
}

impl Serialize for Under {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self {
            Under::Group(g) => s.serialize_str(g.key()),
            Under::Own(h) => s.serialize_str(h),
        }
    }
}

impl<'de> Deserialize<'de> for Under {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Under, D::Error> {
        let text = String::deserialize(d)?;
        Under::read(&text).ok_or_else(|| serde::de::Error::custom("a heading is a group's name or words of its own, not blank"))
    }
}

/// The longest URL a parameter holds, in characters.
pub const MAX_URL: usize = 2048;

/// A parameter: a type's (each type its own value) or, `instance`, each component's. An object parameter is the object's
/// own; with `shared`, it is a shared parameter, the same one in every object and project that holds that GUID.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Parameter {
    pub name: String,
    /// Optional stable identity, user-facing labels and domain of an editable object input.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input: Option<Box<Input>>,
    #[serde(default)]
    pub kind: Kind,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub instance: bool,
    /// Where no type or component sets it: a number (yes/no, true or false), or a material's name.
    #[serde(default)]
    pub value: Value,
    /// Computed from the others, as Revit's formulas are.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub formula: Option<String>,
    /// The heading it is listed under; none, its kind's ([`Parameter::group`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<Under>,
    /// A shared parameter's GUID, which is the same wherever it is used: none, an object parameter.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shared: Option<crate::ids::Guid>,
    /// Reads a dimension and never drives one: a length or an angle that no type or component sets. Until labelled
    /// dimensions exist it holds its `value`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub reporting: bool,
    /// A variant parameter's: the category of the objects whose types it picks.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub of: Option<Category>,
}

/// What a [`Local`] comes to: a number, or what the inputs choose for the object to be made of or drawn in: a material, a line
/// style or a fill pattern.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LocalKind {
    #[default]
    Number,
    Material,
    LineStyle,
    FillPattern,
}

impl LocalKind {
    fn is_number(&self) -> bool {
        *self == LocalKind::Number
    }

    /// The kind of the parameters it chooses among; none for a number.
    fn chosen(self) -> Option<Kind> {
        match self {
            LocalKind::Number => None,
            LocalKind::Material => Some(Kind::Material),
            LocalKind::LineStyle => Some(Kind::LineStyle),
            LocalKind::FillPattern => Some(Kind::FillPattern),
        }
    }
}

/// A result several formulas of an object share, by its name. Nothing sets it and no list of inputs shows it: it is worked
/// out from the parameters and the locals before it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Local {
    pub name: String,
    #[serde(default, skip_serializing_if = "LocalKind::is_number")]
    pub kind: LocalKind,
    /// For a text measurement the formula gives the cap height in the calling units.
    /// A numeric local may instead be `fold(count,seed,step)`. Only the step
    /// can use `iteration()` (one-based) and `carry()` (the preceding result).
    pub formula: Expr,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub measure: Option<Box<TextMeasure>>,
}

/// Advance of the current text parameter using the same face and cap height as the drawn letters.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TextMeasure {
    pub input: String,
    pub font: String,
    #[serde(default)]
    pub bold: Expr,
    #[serde(default)]
    pub italic: Expr,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Input {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<InputRole>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grip: Option<grips::PlanGrip>,
    /// Its title by language code. The one under `und` is in the language of the library it came from, and stands in for the rest.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub labels: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max: Option<f64>,
    /// Bounds use the field's own units (millimetres for lengths). A formula
    /// replaces the fixed bound on its side and reads the whole placement.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_expr: Option<Expr>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_expr: Option<Expr>,
    /// A condition on the finished placement, including the resulting value
    /// itself. An isolated invalid size need not narrow the whole interval.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub valid_if: Option<Expr>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub choices: Vec<Value>,
    /// What each of the choices is called, in their order, by language code as in `labels`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub choice_labels: BTreeMap<String, Vec<String>>,
    /// Conditions affect the editor only. Both the inherited and the saved value are still used.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub locked: Option<Expr>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hidden: Option<Expr>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub controls: Vec<Control>,
}

/// The language code of what a library calls things in a language it doesn't name.
const ANY_LANGUAGE: &str = "und";

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InputRole {
    Width,
    Depth,
    Height,
    Sill,
    Thickness,
    Finish,
    Count,
    Rotation,
}

impl Input {
    fn check(&self, p: &Parameter) -> Result<(), String> {
        if self.id.is_empty()
            || self.id.len() > 128
            || !self.id.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'-' | b'_'))
        {
            return Err(format!("invalid input ID for {}", p.name));
        }
        let words = |k: &str, v: &str| {
            !k.is_empty() && k.len() <= 32 && !v.trim().is_empty() && v.len() <= 1024 && !v.chars().any(char::is_control)
        };
        if self.labels.len() > 64 || !self.labels.iter().all(|(k, v)| words(k, v)) {
            return Err(format!("invalid labels for {}", p.name));
        }
        if let Some(role) = self.role {
            let expected = match role {
                InputRole::Finish => Kind::Material,
                InputRole::Count => Kind::Integer,
                InputRole::Rotation => Kind::Angle,
                _ => Kind::Length,
            };
            if expected != p.kind {
                return Err(format!("incorrect kind of {}", p.name));
            }
        }
        if self.min.is_some() && self.min_expr.is_some()
            || self.max.is_some() && self.max_expr.is_some()
            || self.min.iter().chain(&self.max).any(|x| !x.is_finite())
            || self.fixed_range().empty()
            || ((p.kind.text() || p.kind == Kind::YesNo) && (self.min.is_some() || self.max.is_some() || self.dynamic_range()))
        {
            return Err(format!("invalid range for {}", p.name));
        }
        if let Some(grip) = self.grip {
            grip.check(self, &p.name)?;
        }
        if self.choices.len() > 256
            || (!self.choices.is_empty() && (matches!(p.kind, Kind::ObjectVariant | Kind::YesNo) || p.kind.entry().is_some()))
        {
            return Err(format!("invalid choices for {}", p.name));
        }
        for (i, item) in self.choices.iter().enumerate() {
            if item.is_null() || self.choices[..i].iter().any(|v| same_choice(v, item)) {
                return Err(format!("invalid choice for {}", p.name));
            }
            read(p, item)?;
        }
        if self.choice_labels.len() > 64
            || !self.choice_labels.iter().all(|(k, all)| all.len() == self.choices.len() && all.iter().all(|v| words(k, v)))
        {
            return Err(format!("invalid choice labels for {}: a language gives each of the choices its own", p.name));
        }
        Ok(())
    }

    /// Its title in the language of this code, else as the library it came from has it.
    pub fn title(&self, language: &str) -> Option<&str> {
        self.labels.get(language).or_else(|| self.labels.get(ANY_LANGUAGE)).map(String::as_str)
    }

    /// What a value among its choices is called in the language of this code, else as the library it came from has it.
    pub fn choice_title(&self, language: &str, value: &Value) -> Option<&str> {
        let at = self.choices.iter().position(|item| same_choice(item, value))?;
        self.choice_labels.get(language).or_else(|| self.choice_labels.get(ANY_LANGUAGE))?.get(at).map(String::as_str)
    }

    fn accepts(&self, name: &str, v: &Value) -> Result<(), String> {
        self.fixed_range().check(name, v.as_f64())?;
        if !self.choices.is_empty() && !self.choices.iter().any(|item| same_choice(item, v)) {
            return Err(format!("invalid choice for {name}"));
        }
        Ok(())
    }
}

fn same_choice(a: &Value, b: &Value) -> bool {
    a == b || a.as_f64().zip(b.as_f64()).is_some_and(|(x, y)| x == y)
}

impl Parameter {
    /// The heading it is listed under: its own, else its kind's (lengths, areas, volumes and angles under Dimensions,
    /// materials under Materials and Finishes, the rest under Other).
    pub fn group(&self) -> Under {
        self.group.clone().unwrap_or(Under::Group(match self.kind {
            Kind::Length | Kind::Area | Kind::Volume | Kind::Angle => Group::Dimensions,
            Kind::Material => Group::MaterialsAndFinishes,
            Kind::LineStyle | Kind::FillPattern => Group::Graphics,
            _ => Group::Other,
        }))
    }

    /// The formula that works it out, when one does: then no type or component sets it, and Object Types and Properties
    /// show what it comes to, greyed, as Revit's do.
    pub fn driven(&self) -> Option<&str> {
        self.formula.as_deref()
    }

    /// What it may be on its own, `who` saying which it is: a variant parameter names its category and holds no value,
    /// nothing else names one; a reporting parameter is a length or an angle worked out by no formula; a shared one's GUID
    /// is a GUID.
    pub fn check_own(&self, who: &str) -> Result<(), String> {
        match (self.kind, self.of) {
            (Kind::ObjectVariant, None) => {
                return Err(format!("{who}: a variant parameter needs `of`, the category of the objects whose types it picks"));
            }
            (Kind::ObjectVariant, Some(_)) if !self.value.is_null() => {
                return Err(format!("{who}: a variant parameter holds no value until nested objects exist; leave `value` out"));
            }
            (k, Some(_)) if k != Kind::ObjectVariant => return Err(format!("{who}: `of` is for a variant parameter; leave it out")),
            _ => {}
        }
        if self.reporting {
            if !matches!(self.kind, Kind::Length | Kind::Angle) {
                return Err(format!("{who}: a reporting parameter reads a dimension, so it is a length or an angle"));
            }
            if self.formula.is_some() {
                return Err(format!("{who}: a reporting parameter takes no formula: its dimension says what it is"));
            }
        }
        if let Some(u) = &self.group {
            u.check(who)?;
        }
        if let Some(g) = self.shared
            && g.pending().is_some()
        {
            return Err(format!("{who}: `shared` is a GUID, xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx, not {g}"));
        }
        Ok(())
    }
}

/// A number, or a formula over the object's parameters.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Expr {
    Number(f64),
    Formula(String),
}

impl Default for Expr {
    fn default() -> Expr {
        Expr::Number(0.0)
    }
}

/// The shorthand a form (and a file of 17 or before) names its sketch plane by, from before reference planes: across the
/// object's x and y, swept up (Ref. Level); upright, across x and z, swept along +y (Center (Front/Back), whose normal is
/// -y, so its `from` and `to` are negated and swap places, a formula wrapped as `-(…)`; a revolve's angles stay as they
/// are); or across y and z, swept along x (Center (Left/Right)).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Plane {
    #[default]
    Xy,
    Xz,
    Yz,
}

impl Plane {
    /// The datum it stands for.
    pub fn host(self) -> PlaneRef {
        PlaneRef::Plane(match self {
            Plane::Xy => REF_LEVEL,
            Plane::Xz => CENTER_FRONT_BACK,
            Plane::Yz => CENTER_LEFT_RIGHT,
        })
    }
}

impl Expr {
    /// Its negative: a number's, or the formula wrapped as `-(…)`.
    pub fn negated(&self) -> Expr {
        match self {
            Expr::Number(x) if *x == 0.0 => Expr::Number(0.0),
            Expr::Number(x) => Expr::Number(-x),
            Expr::Formula(f) => Expr::Formula(format!("-({f})")),
        }
    }
}

/// A round profile.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Circle {
    pub centre: [Expr; 2],
    pub radius: Expr,
}

/// A round line: its middle, its radius, and the angles it runs between, degrees counter-clockwise from +x.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Curve {
    pub centre: [Expr; 2],
    pub radius: Expr,
    #[serde(default)]
    pub from: Expr,
    pub to: Expr,
}

/// Where a label's point sits in its lettering: above it, in its middle, or below it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum VAlign {
    Top,
    #[default]
    Middle,
    Bottom,
}

/// A filled area of a symbol (a mask, a solid block, a hatch, a luminaire's lit quadrants): closed `rings` of points (numbers
/// or formulas, as a `line`'s; the last joins the first). An annotation object's is filled as the project's filled region
/// type `type` says (none, `Solid Black`; a mask with `Masking`), the rings after the first its holes. Any other object's is
/// drawn by its plans, under its lines, in the symbol's colour: its rings nested as a drafting filled region's sketch is (a
/// ring inside another a hole in it, a ring inside a hole an island), filled with the project's fill pattern `pattern` names,
/// drafting or model (none, or one the project lacks, solid), over its `ground`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Fill {
    pub rings: Vec<Vec<[Expr; 2]>>,
    /// Circular boundaries and holes, in the same axes as the straight rings.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub circles: Vec<Circle>,
    /// An annotation object's alone.
    #[serde(default, skip_serializing_if = "Option::is_none", rename = "type")]
    pub type_name: Option<String>,
    /// Any other object's alone: the fill pattern, or a parameter of the kind `fillpattern` or a choice of one, whose it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pattern: Option<String>,
    /// Any other object's alone: its pattern lies by the model's axes, so it runs on from one to the next, instead of turning
    /// with what it is drawn on.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub fixed: bool,
    /// Any other object's alone: what is under its pattern, over the symbols before it in its list and all that lies under the
    /// object. The number of a pen, 1 to 255 in the pen set of the view, for that pen's colour; -1 for the paper's; 0, as with
    /// no `ground`, for what is there already. With one, rings that enclose nothing draw nothing, as a mask's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ground: Option<Expr>,
}

impl Fill {
    /// Its numbers and formulas: its points' and its ground's.
    pub fn exprs(&self) -> impl Iterator<Item = &Expr> {
        let circles = self.circles.iter().flat_map(|c| c.centre.iter().chain([&c.radius]));
        self.rings.iter().flatten().flatten().chain(circles).chain(&self.ground)
    }

    pub fn exprs_mut(&mut self) -> impl Iterator<Item = &mut Expr> {
        let circles = self.circles.iter_mut().flat_map(|c| c.centre.iter_mut().chain([&mut c.radius]));
        self.rings.iter_mut().flatten().flatten().chain(circles).chain(&mut self.ground)
    }

    fn round<'a>(&'a self, mut n: impl FnMut(&'a Expr) -> Result<f64, String>) -> Result<Vec<Vec<P2>>, String> {
        self.circles
            .iter()
            .map(|c| {
                let centre = P2(n(&c.centre[0])?, n(&c.centre[1])?);
                let radius = n(&c.radius)?;
                if radius <= 0. {
                    return Err("a fill circle needs a positive radius".into());
                }
                Ok(disc(centre, radius))
            })
            .collect()
    }
}

/// Which size a typed component label uses. Model heights and wrap widths are in model mm,
/// paper heights and widths in paper mm. With Type the size comes from the text type.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LabelSize {
    #[default]
    Type,
    Paper,
    Model,
}

impl LabelSize {
    fn is_type(&self) -> bool {
        *self == Self::Type
    }
}

/// Two templates whose fields follow a numeric condition.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LabelChoice {
    pub test: Expr,
    pub yes: String,
    pub no: String,
}

/// Geometry of one hard paragraph, in the same units as the label height.
/// The first line and the following lines have independent left margins.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LabelParagraph {
    /// Left, centre, right or full justification (1 through 4).
    pub align: Expr,
    pub line_spacing: Expr,
    pub indents: [Expr; 3],
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tabs: Vec<Expr>,
}

pub use crate::text::ParagraphLayout;

/// A local character style. A run can change its own formatting and pen
/// independently of the face and pen used by the rest of the label.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LabelRunStyle {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<Expr>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bold: Option<Expr>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub italic: Option<Expr>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub underline: Option<Expr>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pen: Option<Expr>,
}

impl LabelRunStyle {
    fn exprs(&self) -> impl Iterator<Item = &Expr> {
        [&self.size, &self.bold, &self.italic, &self.underline, &self.pen].into_iter().flatten()
    }

    fn exprs_mut(&mut self) -> impl Iterator<Item = &mut Expr> {
        [&mut self.size, &mut self.bold, &mut self.italic, &mut self.underline, &mut self.pen].into_iter().flatten()
    }
}

/// Formulas specific to one occurrence of a text type. The anchor grid has three
/// columns per row, from top left (1) to bottom right (9).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LabelOverrides {
    /// An optional caption has no ink when its referenced fields are empty.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hide_empty: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anchor: Option<Expr>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bold: Option<Expr>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub italic: Option<Expr>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub underline: Option<Expr>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width_factor: Option<Expr>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tracking: Option<Expr>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line_spacing: Option<Expr>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub paragraphs: Vec<LabelParagraph>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub run_styles: Vec<LabelRunStyle>,
    /// Label-local fields giving the first number and the step per array member.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub series: BTreeMap<String, [Expr; 2]>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub choices: BTreeMap<String, LabelChoice>,
}

impl LabelOverrides {
    fn exprs(&self) -> impl Iterator<Item = &Expr> {
        [&self.anchor, &self.bold, &self.italic, &self.underline, &self.width_factor, &self.tracking, &self.line_spacing]
            .into_iter()
            .flatten()
            .chain(self.paragraphs.iter().flat_map(|p| [&p.align, &p.line_spacing].into_iter().chain(&p.indents).chain(&p.tabs)))
            .chain(self.run_styles.iter().flat_map(LabelRunStyle::exprs))
            .chain(self.series.values().flatten())
            .chain(self.choices.values().map(|c| &c.test))
    }

    fn exprs_mut(&mut self) -> impl Iterator<Item = &mut Expr> {
        [
            &mut self.anchor,
            &mut self.bold,
            &mut self.italic,
            &mut self.underline,
            &mut self.width_factor,
            &mut self.tracking,
            &mut self.line_spacing,
        ]
        .into_iter()
        .flatten()
        .chain(
            self.paragraphs
                .iter_mut()
                .flat_map(|p| [&mut p.align, &mut p.line_spacing].into_iter().chain(&mut p.indents).chain(&mut p.tabs)),
        )
        .chain(self.run_styles.iter_mut().flat_map(LabelRunStyle::exprs_mut))
        .chain(self.series.values_mut().flatten())
        .chain(self.choices.values_mut().map(|c| &mut c.test))
    }
}

/// A symbol's editable lettering, anchored at `at`. The value can read parameters and local formulas.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Label {
    pub at: [Expr; 2],
    pub height: Expr,
    pub value: String,
    #[serde(default, skip_serializing_if = "Align::is_left")]
    pub align: Align,
    /// The text type its lettering is drawn in: the object's own (`ObjectDefinition::text_types`), else the project's of that name;
    /// none, the object's stroke lettering at `height`, as before. With a type, the type's size is its height.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text_type: Option<String>,
    /// Character and paragraph overrides, using character offsets in the template.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub runs: Vec<crate::text::Run>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub overrides: Option<Box<LabelOverrides>>,
    #[serde(default, rename = "size_mode", skip_serializing_if = "LabelSize::is_type")]
    pub size: LabelSize,
    /// Additional space between adjacent letters on each line, in cap heights.
    /// The text remains editable and its width follows the current letters.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub letter_spacing: Vec<f64>,
    /// Where `at` sits in its lettering; the middle of the line unless it says.
    #[serde(default, skip_serializing_if = "VAlign::is_middle")]
    pub valign: VAlign,
    /// Available width. A text type wraps at this width. Single-line stroke lettering scales down to fit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wrap: Option<Expr>,
    /// Rotation in degrees about the anchor. An explicit angle follows component placement.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub angle: Option<Expr>,
    /// The parameters it shows, as Revit's Edit Label lists them; none, it letters `value` as it is. With parts its `value`
    /// is theirs as `{Parameter}` text ([`Label::parts_value`]), which a build from before parts letters the same.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub parts: Vec<LabelPart>,
}

/// One parameter a label shows: the object's parameter, words before and after its value, what the Object Editor shows when
/// it says nothing, and whether the next part starts a line of its own. A part whose parameter says nothing is left out,
/// its words too.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LabelPart {
    pub parameter: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub prefix: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub suffix: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub sample: String,
    #[serde(default, rename = "break", skip_serializing_if = "std::ops::Not::not")]
    pub line_break: bool,
}

/// The most parts a label shows.
pub const MAX_LABEL_PARTS: usize = 32;

impl Label {
    fn exprs(&self) -> impl Iterator<Item = &Expr> {
        self.at.iter().chain([&self.height]).chain(&self.wrap).chain(&self.angle).chain(self.overrides.iter().flat_map(|o| o.exprs()))
    }

    /// Parts `parts` as one `{Parameter}` text: each its prefix, `{parameter}` and suffix, a space between two on a line and
    /// a line's end after one that breaks.
    pub fn parts_value(parts: &[LabelPart]) -> String {
        let mut out = String::new();
        for (k, p) in parts.iter().enumerate() {
            if k > 0 {
                out.push(if parts[k - 1].line_break { '\n' } else { ' ' });
            }
            out.push_str(&format!("{}{{{}}}{}", p.prefix, p.parameter, p.suffix));
        }
        out
    }

    /// The parts a `{Parameter}` text of an older object says, where parts say it the same ([`Label::parts_value`]): the
    /// words before the first its prefix, after the last its suffix, and between two the first's suffix up to the space or
    /// the line's end between them, the rest the next one's prefix. None for one that names no parameter or can't be said so.
    pub fn parts_of(value: &str) -> Option<Vec<LabelPart>> {
        // A part has no number format of its own.
        if value.contains(":%") {
            return None;
        }
        let names = fields(value).ok()?;
        if names.is_empty() {
            return None;
        }
        // The words round each `{…}`: before the first, between each two, after the last.
        let mut words: Vec<&str> = Vec::new();
        let mut rest = value;
        for _ in &names {
            let open = rest.find('{')?;
            let close = rest[open..].find('}')? + open;
            words.push(&rest[..open]);
            rest = &rest[close + 1..];
        }
        words.push(rest);
        let mut parts: Vec<LabelPart> = names.iter().map(|n| LabelPart { parameter: n.to_string(), ..LabelPart::default() }).collect();
        if let (Some(first), Some(last)) = (words.first(), words.last()) {
            parts[0].prefix = first.to_string();
            parts[names.len() - 1].suffix = last.to_string();
        }
        for k in 1..names.len() {
            let between = words[k];
            let (cut, line_break) = match (between.find('\n'), between.find(' ')) {
                (Some(n), _) => (n, true),
                (None, Some(sp)) => (sp, false),
                (None, None) => return None,
            };
            parts[k - 1].suffix = between[..cut].to_string();
            parts[k - 1].line_break = line_break;
            parts[k].prefix = between[cut + 1..].to_string();
        }
        (Label::parts_value(&parts) == value && parts.iter().all(|p| part_words(p).is_ok())).then_some(parts)
    }
}

/// Why part `p`'s words can't be kept, if they can't: each on one line, without braces, up to [`MAX_TEXT`] characters.
fn part_words(p: &LabelPart) -> Result<(), String> {
    for (what, words) in [("prefix", &p.prefix), ("suffix", &p.suffix), ("sample", &p.sample)] {
        if words.chars().count() > MAX_TEXT || words.chars().any(char::is_control) {
            return Err(format!("its {what} is words of up to {MAX_TEXT} characters on one line"));
        }
        if words.contains(['{', '}']) {
            return Err(format!("its {what} `{words}` has a brace, which a label's words can't hold"));
        }
    }
    Ok(())
}

impl ObjectDefinition {
    /// Each label with parts given its `value` as their `{Parameter}` text ([`Label::parts_value`]), which a build from
    /// before parts letters the same: what the `object` command does to what it is given.
    pub fn settle_labels(&mut self) {
        for l in self.symbols.iter_mut().filter_map(|y| y.text.as_mut()).filter(|l| !l.parts.is_empty()) {
            l.value = Label::parts_value(&l.parts);
        }
    }
}

/// What a label of no parameter says in the Object Editor.
pub const EMPTY_LABEL: &str = "<Label>";

/// What label `l` letters for `values`: its parts, each its prefix, value and suffix (one that says nothing left out), a
/// space between two on a line; or, with none, its `value` with each `{Parameter}` read (`placeholder`: a name the object
/// hasn't left in braces). With `samples` (the Object Editor's drawing) a part shows its sample, else its parameter's name,
/// and a label of nothing [`EMPTY_LABEL`].
pub(crate) fn label_text(
    l: &Label,
    values: &BTreeMap<String, Val>,
    parameters: &[Parameter],
    samples: bool,
    placeholder: bool,
) -> Result<String, String> {
    if l.parts.is_empty() {
        // A label of no parameter yet (the Label tool's, while Edit Label is open) says so in the Object Editor, where it is
        // seen and picked.
        if samples && l.value.trim().is_empty() {
            return Ok(EMPTY_LABEL.to_string());
        }
        return if placeholder { said_text_or_placeholder(&l.value, values, parameters) } else { said_text(&l.value, values, parameters) };
    }
    let mut out = String::new();
    let mut broke = None;
    for p in &l.parts {
        // In the Object Editor, as Revit's, a part shows its Sample Value, else its parameter's name; in a project, its value.
        let said = if samples {
            if p.sample.trim().is_empty() { p.parameter.clone() } else { p.sample.clone() }
        } else {
            said_text_in(&format!("{{{}}}", p.parameter), values, parameters, false, placeholder)?
        };
        if said.trim().is_empty() {
            continue;
        }
        if let Some(b) = broke {
            out.push(if b { '\n' } else { ' ' });
        }
        out.push_str(&format!("{}{said}{}", p.prefix, p.suffix));
        broke = Some(p.line_break);
        if out.chars().count() > MAX_TEXT {
            return Err(format!("its text is longer than {MAX_TEXT} characters"));
        }
    }
    Ok(out)
}

impl VAlign {
    fn is_middle(&self) -> bool {
        *self == VAlign::Middle
    }
}

/// A change of pen over the expanded text, in character indices. None
/// returns to the component's own colour, even under an indexed base pen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LabelPen {
    pub from: usize,
    pub to: usize,
    pub pen: Option<u8>,
}

/// Evaluated style of a component label. A nested object keeps its own text type after placement.
#[derive(Clone, Debug, PartialEq)]
pub struct LabelLayout {
    pub name: Option<String>,
    pub own: Option<crate::text::TextType>,
    pub size: LabelSize,
    pub paragraphs: Vec<ParagraphLayout>,
    pub runs: Vec<crate::text::Run>,
    pub pens: Vec<LabelPen>,
    pub angle: Option<f64>,
    pub valign: VAlign,
    pub wrap: Option<f64>,
    pub spacing: Vec<f64>,
}

/// A mark in the object's own axes. A fill keeps its rings, the fill
/// pattern it names (none, solid), where the pattern starts and which way its x runs (the object's origin and x axis,
/// placed with the component, so the pattern turns with it, unless it is `fixed` to the model's) and what it lies over.
#[derive(Clone, Debug, PartialEq)]
pub enum Mark {
    Line(Vec<P2>),
    Dot {
        centre: P2,
        radius: f64,
    },
    Label {
        at: P2,
        height: f64,
        text: String,
        align: Align,
        layout: Box<LabelLayout>,
    },
    Fill {
        rings: Vec<Vec<P2>>,
        pattern: Option<String>,
        origin: P2,
        x: P2,
        fixed: bool,
        ground: Option<Ground>,
    },
    /// What the rings enclose hides all that is drawn before it.
    Mask(Vec<Vec<P2>>),
}

/// What hides all that is drawn before a fill, under its pattern: the paper, or the colour of a pen of the view's set.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ground {
    Paper,
    Pen(u8),
}

/// What a symbol says it is drawn in: a colour of its own, a pen of the view's set and, for a line, the line style whose
/// pattern it has. What it leaves out is the element's.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Ink {
    pub color: Option<[u8; 3]>,
    pub pen: Option<u8>,
    pub style: Option<Arc<str>>,
    /// The resolved display level within a component, lowest first. None keeps the ordinary mark order.
    pub order: Option<u8>,
}

/// A mark, the subcategory key it is drawn in (`dooropening`; none, its object's category) and its symbol's ink.
pub type Tagged = (Mark, Option<&'static str>, Ink);

impl Mark {
    /// The same mark with every point taken through `f`.
    pub fn map(&self, f: impl Fn(P2) -> P2) -> Mark {
        match self {
            Mark::Line(pts) => Mark::Line(pts.iter().map(|p| f(*p)).collect()),
            Mark::Dot { centre, radius } => Mark::Dot { centre: f(*centre), radius: *radius },
            Mark::Label { at, height, text, align, layout } => {
                let mut layout = layout.clone();
                let anchor = f(*at);
                if let Some(degrees) = layout.angle {
                    let (s, c) = degrees.to_radians().sin_cos();
                    let axis = f(*at + P2(c, s)) - anchor;
                    layout.angle = Some(axis.1.atan2(axis.0).to_degrees());
                }
                Mark::Label { at: anchor, height: *height, text: text.clone(), align: *align, layout }
            }
            Mark::Fill { rings, pattern, origin, x, fixed, ground } => Mark::Fill {
                rings: rings.iter().map(|l| l.iter().map(|p| f(*p)).collect()).collect(),
                pattern: pattern.clone(),
                origin: if *fixed { *origin } else { f(*origin) },
                x: if *fixed { *x } else { f(*x) },
                fixed: *fixed,
                ground: *ground,
            },
            Mark::Mask(rings) => Mark::Mask(rings.iter().map(|l| l.iter().map(|p| f(*p)).collect()).collect()),
        }
    }

    /// The points it is drawn through or from: a line's, a dot's centre, a label's anchor, a fill's rings'.
    pub fn points(&self) -> Vec<P2> {
        match self {
            Mark::Line(pts) => pts.clone(),
            Mark::Dot { centre, .. } => vec![*centre],
            Mark::Label { at, .. } => vec![*at],
            Mark::Fill { rings, .. } | Mark::Mask(rings) => rings.iter().flatten().copied().collect(),
        }
    }
}

/// A disc as the plan draws it.
pub fn disc(centre: P2, radius: f64) -> Vec<P2> {
    let at = |k: usize| (std::f64::consts::TAU * k as f64 / DISC_SIDES as f64).sin_cos();
    (0..DISC_SIDES).map(at).map(|(s, c)| P2(centre.0 + radius * c, centre.1 + radius * s)).collect()
}

use openarchistudio_oas::FILL_DISC_SIDES as DISC_SIDES;

/// A component fill shares its ring limits with the editor and converter.
/// An annotation object's fill has its own limits in `annotation::check`.
pub use openarchistudio_oas::{MAX_LOOP_POINTS, MAX_LOOPS, max_fill_loops};
/// Preserve the aggregate vertex budget even for fills with one long boundary.
pub const MAX_SYMBOL_POINTS: usize = 65_536;

/// What a component's fill's `rings` enclose, solved as a drafting filled region's sketch is (`sketch::solve`): each outline
/// with its holes, an island in a hole an outline of its own; or what is wrong with them, each edge named by its place among
/// all the rings' edges (from 0).
pub fn fill_profile(rings: &[Vec<P2>]) -> Result<crate::sketch::Profile, Vec<crate::sketch::Problem>> {
    let lines: Vec<crate::sketch::SketchLine> =
        rings.iter().flat_map(|ring| crate::geom::ring_edges(ring).map(|(a, b)| crate::sketch::SketchLine::new(a, b))).collect();
    crate::sketch::solve(&lines)
}

/// What a mask's rings enclose. A formula may bring two corners together or lay an edge over another, and a mask is only there
/// to hide: edges too short to draw are left out, and rings that enclose nothing hide nothing.
pub fn mask_regions(rings: &[Vec<P2>]) -> Vec<crate::geom::Region> {
    if let Ok(profile) = fill_profile(rings) {
        return profile.regions;
    }
    let thin = |ring: &Vec<P2>| {
        let mut kept: Vec<P2> = Vec::with_capacity(ring.len());
        for p in ring {
            if kept.last().is_none_or(|q| q.dist(*p) > crate::model::TOL) {
                kept.push(*p);
            }
        }
        while kept.len() > 1 && kept[0].dist(kept[kept.len() - 1]) <= crate::model::TOL {
            kept.pop();
        }
        kept
    };
    let rings: Vec<_> = rings.iter().map(thin).filter(|ring| ring.len() > 2).collect();
    fill_profile(&rings).map(|profile| profile.regions).unwrap_or_default()
}

/// A mark an object's plan draws in its own axes, and no view shows otherwise (a door's swing, a socket's circle): a `line`
/// through points, an `arc`, a `text` label, a `dot`, a solid disc, or a `fill`, a filled area; `visible` (a yes/no parameter, or a
/// formula) whether it's there; `color` the colour it is drawn in (none, the element's: its category's, or what the view
/// gives it), which a view's override of the element, its category or its subcategory that sets a colour overrides in turn.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Symbol {
    /// Its id and GUID, as an element's: given when it's made, kept while it stays where it is in its list.
    #[serde(default, skip_serializing_if = "crate::ids::unset")]
    pub id: crate::ids::Id,
    #[serde(default, skip_serializing_if = "crate::ids::Guid::is_nil")]
    pub guid: crate::ids::Guid,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub line: Vec<[Expr; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub arc: Option<Curve>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<Label>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dot: Option<Circle>,
    /// A filled area; none for a line, an arc, a text or a dot.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fill: Option<Fill>,
    /// A component's dot or fill that is not seen itself: it hides, in the colour of the paper, the symbols before it in its
    /// list and what lies under the object.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub mask: bool,
    /// The project's line style its line or arc is drawn in, or a parameter of the kind `linestyle` or a choice of one, whose it
    /// is; none, `Thin Lines`. A component's takes the style's pattern alone: its pen and its colour are its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub style: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub visible: Option<Expr>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<[u8; 3]>,
    /// The number of the pen it is drawn in, 1 to 255 in the pen set of the view, whose colour and width it takes; a formula may
    /// say 0, or any other number no pen has, for the element's own. A component's only; without a set it changes nothing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pen: Option<Expr>,
    /// An optional display priority within a component, above zero and up to 50. The nearest of
    /// 10, 20, 30, 40 and 50 wins. A formula can return zero to keep the ordinary mark order.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub order: Option<Expr>,
    /// The subcategory of its object's category it is drawn in, by its English name (`Opening`: a door's swing, a window's
    /// opening lines), which a view hides and restyles apart from the rest ([`crate::graphics::SUBCATEGORIES`]); none, the
    /// category itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subcategory: Option<String>,
    /// Its Visibility Settings (F8): the detail levels it is drawn at; none, Medium and Fine
    /// ([`visibility::SYMBOL_DEFAULT`]), as a plan's symbols always were.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub visibility: Option<Visibility>,
    /// Draw it again and again, as a form's `repeat`: up to two rows `[count, dx, dy]`, numbers or formulas, `count` the total
    /// with the first. None on an annotation object.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub repeat: Vec<[Expr; 3]>,
}

/// What a connector joins: `power` carries a load, `switch` only switches one, `pipe` joins a pipe of its `domain`, `data`
/// a data cable and `earthing` an earthing conductor.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ConnectorKind {
    #[default]
    Power,
    Switch,
    Pipe,
    Data,
    Earthing,
}

impl ConnectorKind {
    /// Whether it is an electrical device's, which has a `system` and draws (or switches) a load.
    pub fn electrical(self) -> bool {
        matches!(self, ConnectorKind::Power | ConnectorKind::Switch)
    }
}

/// What a pipe connector carries: cold or hot water, waste (sewage), vent, storm water or gas.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Domain {
    Cold,
    Hot,
    Waste,
    Vent,
    Storm,
    Gas,
}

/// Which way what it carries goes through it: into the object (`in`, as water into a basin), out of it (`out`, as waste
/// from a WC) or either way (`both`, the default).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Flow {
    In,
    Out,
    #[default]
    Both,
}

impl Flow {
    fn is_both(&self) -> bool {
        *self == Flow::Both
    }
}

/// The largest connector size, mm.
pub const MAX_CONNECTOR_SIZE: f64 = 2000.0;

/// How a connector's load is shared among its poles: the same on each (`power-balanced`), or each its own
/// (`power-unbalanced`); a `switch` has none.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ConnectorSystem {
    #[default]
    PowerBalanced,
    PowerUnbalanced,
    Switch,
}

/// A connector's load in volt-amperes: one number (shared evenly among the poles), or, for an unbalanced connector,
/// one for each pole.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Load {
    One(Expr),
    PerPhase(Vec<Expr>),
}

impl Default for Load {
    fn default() -> Load {
        Load::One(Expr::default())
    }
}

/// Where an object joins a system, as Revit's connector does: what an electrical device draws, what a switch controls, where
/// a pipe or a cable meets it. `voltage`, `load_va` and `power_factor` are numbers or formulas over the object's parameters,
/// so a type or a component can set them, and so are its place (`at`, in the object's axes: x along it, y to its left, z up
/// from its base), the way it faces (`direction`, out of the object: the way a pipe leaves it) and its `size`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Connector {
    /// Its id and GUID, as an element's: given when it's made, kept while it stays where it is in its list.
    #[serde(default, skip_serializing_if = "crate::ids::unset")]
    pub id: crate::ids::Id,
    #[serde(default, skip_serializing_if = "crate::ids::Guid::is_nil")]
    pub guid: crate::ids::Guid,
    /// What it's called in its object (`Waste`, `Cold water`), for people; none is fine.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    pub kind: ConnectorKind,
    /// How a `power` connector shares its load, or `switch`; the other kinds have none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub system: Option<ConnectorSystem>,
    /// What a `pipe` connector carries; none on a pipe fitting or accessory, which takes its pipe's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub domain: Option<Domain>,
    #[serde(default, skip_serializing_if = "Flow::is_both")]
    pub flow: Flow,
    /// Where it is, mm, in the object's axes. A `pipe`, `data` or `earthing` connector has one; an electrical device's may.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<[Expr; 3]>,
    /// The way it faces, out of the object, in its axes: any length but none. A `pipe` connector has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub direction: Option<[Expr; 3]>,
    /// Its size, mm: a pipe connector's nominal diameter, which it has.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<Expr>,
    #[serde(default = "one_pole")]
    pub poles: u8,
    /// Volts.
    #[serde(default)]
    pub voltage: Expr,
    #[serde(default)]
    pub load_va: Load,
    #[serde(default = "unity")]
    pub power_factor: Expr,
    /// What the device is for: `lighting`, `receptacle`…, as a schedule would group it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub classification: String,
}

fn one_pole() -> u8 {
    1
}

fn unity() -> Expr {
    Expr::Number(1.0)
}

/// A component's connector, worked out, with its place and the way it faces in the model (none for one without a place).
pub type PlacedConnector = (ConnectorValues, Option<[f64; 3]>, Option<[f64; 3]>);

/// A connector, worked out for one type and one component's values.
#[derive(Clone, Debug, PartialEq)]
pub struct ConnectorValues {
    pub id: crate::ids::Id,
    pub guid: crate::ids::Guid,
    pub name: String,
    pub kind: ConnectorKind,
    pub system: Option<ConnectorSystem>,
    pub domain: Option<Domain>,
    pub flow: Flow,
    /// In the object's axes, mm.
    pub at: Option<[f64; 3]>,
    /// A unit vector, in the object's axes.
    pub direction: Option<[f64; 3]>,
    /// mm.
    pub size: Option<f64>,
    pub poles: u8,
    pub voltage: f64,
    /// The whole load, VA: the phases' sum.
    pub load_va: f64,
    /// Each phase's load, VA; none for a switch.
    pub load_va_by_phase: Vec<f64>,
    pub power_factor: f64,
    pub classification: String,
}

/// The colour of a surface that has no material assigned. Components and
/// transparency are fractions of one. A positive pen takes precedence over RGB.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FormTint {
    /// Keep the opacity expression of an imported textured surface. The
    /// material still supplies the colour, mapping and image.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub material_opacity: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rgb: Option<[Expr; 3]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transparency: Option<Expr>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pen: Option<Expr>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled: Option<Expr>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tint {
    /// RGB and transparency as a percentage.
    Color([u8; 3], u8),
    /// A model pen, or the instance's own pen when zero.
    Pen(u8),
}

impl FormTint {
    fn exprs(&self) -> impl Iterator<Item = &Expr> {
        self.rgb.iter().flatten().chain(&self.transparency).chain(&self.pen).chain(&self.enabled)
    }

    fn evaluated<'a>(&'a self, mut num: impl FnMut(&'a Expr) -> Result<f64, String>) -> Result<Option<Tint>, String> {
        if let Some(on) = &self.enabled
            && num(on)? == 0.
        {
            return Ok(None);
        }
        if let Some(pen) = &self.pen {
            let n = num(pen)?;
            if n == -1. {
                return Ok(Some(Tint::Pen(0)));
            }
            if n.fract() == 0. && (1.0..=255.0).contains(&n) {
                return Ok(Some(Tint::Pen(n as u8)));
            }
        }
        let Some([r, g, b]) = &self.rgb else { return Ok(None) };
        let mut channel = |value| num(value).map(|v| (v.clamp(0., 1.) * 255.).round() as u8);
        let rgb = [channel(r)?, channel(g)?, channel(b)?];
        let transparency = self.transparency.as_ref().map(num).transpose()?.unwrap_or_default();
        Ok(Some(Tint::Color(rgb, (transparency.clamp(0., 1.) * 100.).round() as u8)))
    }
}

/// A form's solar shadow settings may vary independently with its instance parameters.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged, deny_unknown_fields)]
pub enum FormShadow {
    Fixed(visibility::Shadow),
    Conditional { cast_formula: Expr, receive_formula: Expr },
}

impl FormShadow {
    fn evaluated<'a>(&'a self, mut num: impl FnMut(&'a Expr) -> Result<f64, String>) -> Result<visibility::Shadow, String> {
        match self {
            Self::Fixed(settings) => Ok(*settings),
            Self::Conditional { cast_formula, receive_formula } => {
                let cast = match num(cast_formula)? {
                    0.0 => visibility::ShadowCast::Auto,
                    1.0 => visibility::ShadowCast::On,
                    2.0 => visibility::ShadowCast::Off,
                    _ => return Err("shadow casting formula must give 0, 1 or 2".into()),
                };
                let receive = match num(receive_formula)? {
                    0.0 => false,
                    1.0 => true,
                    _ => return Err("shadow receiving formula must give 0 or 1".into()),
                };
                Ok(visibility::Shadow { cast, receive })
            }
        }
    }
}

/// A solid of an object, in its own axes (x along the component's angle, y to its left, z up from
/// its base): a profile drawn on `host` and swept along its normal from `from` to `to`; or, with an
/// `axis`, turned about it from `from` to `to` degrees; or triangles, as a file brings them. A
/// material's name, or a material parameter's, says what it's made of; `visible` (a yes/no
/// parameter, or a formula) whether it's there. A `void` is no solid: it cuts the solid forms listed
/// before it that it passes through, and is never seen itself.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, try_from = "FormIn")]
pub struct Form {
    /// Its id and GUID, as an element's: given when it's made, kept while it stays where it is in its list.
    #[serde(default, skip_serializing_if = "crate::ids::unset")]
    pub id: crate::ids::Id,
    #[serde(default, skip_serializing_if = "crate::ids::Guid::is_nil")]
    pub guid: crate::ids::Guid,
    /// The plane its profile is drawn on, in that plane's axes, and swept along its normal from `from` to `to`
    /// (Revit's Extrusion Start and End); a revolve turns in it. Ref. Level unless said.
    #[serde(default)]
    pub host: PlaneRef,
    /// Its profile's lines and arcs, and a revolve's axis line ([`sketch`]): in place of a file of 17's `profile`,
    /// `circle` and `axis`, which are read as such lines.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sketch: Vec<sketch::FormLine>,
    /// Rectangular grid of bars. Counts on the two sketch axes and their common width in millimetres.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lattice: Option<[Expr; 3]>,
    /// How many sides a whole turn of its circles and arcs has, and of a revolve about its axis, when its designer says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub circle_segments: Option<Expr>,
    /// Round each profile arc's share of an explicit full turn to the
    /// nearest chord count (1), or up as usual (0 or absent).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nearest_arc_segments: Option<Expr>,
    /// Tangent panels per full turn for a bent sheet with a circular generator.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tangent_segments: Option<u16>,
    /// Use a radius-dependent tangent pitch on each arc in the profile.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub tangent_arcs: bool,
    /// Extent of the untrimmed sheet in sketch coordinates (left, bottom, right, top).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile_bounds: Option<Box<[Expr; 4]>>,
    /// A fillet between a straight sweep's sides and its end face, in mm.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_radius: Option<Expr>,
    /// Number of disjoint clipping rectangles and the step in local x and y.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bounds_array: Option<Box<[Expr; 3]>>,
    /// Its start and end along its plane's normal; a revolve's, the angles it turns from and to, right-handed from its
    /// axis' first point toward its second, a full turn at most.
    #[serde(default)]
    pub from: Expr,
    #[serde(default)]
    pub to: Expr,
    /// Keep a face when both ends of an extrusion coincide, or mark a
    /// mesh as an open surface. Neither contributes volume or cuts solids.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub allow_surface: bool,
    /// Its faces count in schedules and its volume doesn't, as for a pane drawn without its edges.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub no_volume: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub void: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub material: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub visible: Option<Expr>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shadow: Option<Box<FormShadow>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tint: Option<Box<FormTint>>,
    /// Texture axes in object space, or tile coordinates at the vertices of a polyhedron.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub texture_map: Option<Box<texture::Definition>>,
    /// Shared, so an undo step's copy of the model doesn't copy it.
    #[serde(default, skip_serializing_if = "no_mesh")]
    pub mesh: Arc<Vec<[P3; 3]>>,
    /// Scale on the three local axes, then translation in millimetres.
    /// Keep a shared source mesh through dimension edits and undo.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mesh_transform: Option<Box<[[Expr; 3]; 2]>>,
    /// Local z threshold and lift, before scaling. Move the entire upper
    /// part together so a sloping end retains its angle as a post extends.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mesh_lift: Option<Box<[Expr; 2]>>,
    /// Faces whose corners formulas place, in the object's own axes. Shared, as a mesh is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub polyhedron: Option<Arc<Polyhedron>>,
    /// Lettering in local XY, measured in model millimetres. Its contours
    /// are evaluated with the other dimensions and swept from 'from' to 'to'.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inscription: Option<Box<Label>>,
    /// Local arrays. Each row gives the count including the seed and
    /// displacement to the next occurrence in x, y and z (mm).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub repeat: Vec<[Expr; 4]>,
    /// Copies of the whole solid about one axis in object coordinates.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub radial: Option<Box<array::Radial>>,
    /// Runs of corners repeated within one extrusion's closed outline.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub profile_rows: Vec<array::ProfileRow>,
    /// Turns and scales of the whole form, in the order its local axes are
    /// established: the last acts on it first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub transforms: Vec<Transform>,
    /// A Blend's top (F6): lines in its host plane's axes, at `to` along its normal; its `sketch` is then its base, at `from`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub top: Vec<sketch::FormLine>,
    /// A Sweep's profile, or a Swept Blend's two (F6): its `sketch` is then the path they are swept along.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sweep: Option<forms::Swept>,
    /// Edit Vertices' Twist (F6): a Blend's top's, or a Swept Blend's second profile's, first vertex moved on by so many.
    #[serde(default, skip_serializing_if = "is_zero_i32")]
    pub twist: i32,
    /// Its Visibility Settings (F8): the views it is drawn in by the way they look and their detail level. None draws as a
    /// file of 17 did. A void cuts whatever they say: they are drawing, and a void is never drawn.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub visibility: Option<Visibility>,
    /// What a void cuts (F10d): none, [`Cuts::Both`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cuts: Option<Cuts>,
    /// A solid's group, or the distinct group of a bounded cutter trimmed
    /// by subsequent voids. A void names either solids or cutters.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub group: String,
    /// The groups a void cuts, of the forms listed before it: none, all of them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cut_groups: Vec<String>,
    /// Which way a void goes on without an end. With no sketch it takes its whole plane.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reach: Option<cutting::Reach>,
    /// A void that leaves only what is inside it of the forms it cuts.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub inside: bool,
}

/// What a void cuts (F10d): the solid forms listed before it that it reaches, and in a door's or a window's object the wall
/// it stands in where it reaches into it, whatever its place in the list (`both`, a void's unless said); the wall alone
/// (`host`: an opening's void round the frame, which it would otherwise cut away); or the forms alone (`forms`: a sash's
/// light, which cuts the sash and leaves the wall its rectangle).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Cuts {
    #[default]
    Both,
    Host,
    Forms,
}

impl Cuts {
    /// Whether it cuts the solid forms listed before it.
    pub fn forms(self) -> bool {
        self != Cuts::Host
    }

    /// Whether it cuts the host.
    pub fn host(self) -> bool {
        self != Cuts::Forms
    }
}

impl Form {
    fn appearance_exprs(&self) -> impl Iterator<Item = &Expr> {
        let fields = match self.shadow.as_deref() {
            Some(FormShadow::Conditional { cast_formula, receive_formula }) => Some([cast_formula, receive_formula]),
            _ => None,
        };
        fields.into_iter().flatten().chain(self.tint.iter().flat_map(|t| t.exprs()))
    }

    /// What it cuts, a void: as it says, else both.
    pub fn cuts(&self) -> Cuts {
        self.cuts.unwrap_or_default()
    }

    /// Whether its faces come from a mesh, polyhedron or the contours of letters.
    pub fn faceted(&self) -> bool {
        !self.mesh.is_empty() || self.polyhedron.is_some() || self.inscription.is_some()
    }
}

fn is_zero_i32(x: &i32) -> bool {
    *x == 0
}

fn no_mesh(mesh: &Arc<Vec<[P3; 3]>>) -> bool {
    mesh.is_empty()
}

/// A form as a command or a file gives it: `host`, or `plane`, the shorthand from before reference planes ([`Plane`]).
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FormIn {
    #[serde(default)]
    id: crate::ids::Id,
    #[serde(default)]
    guid: crate::ids::Guid,
    #[serde(default)]
    host: Option<PlaneRef>,
    #[serde(default)]
    plane: Option<Plane>,
    #[serde(default)]
    sketch: Vec<sketch::FormLine>,
    #[serde(default)]
    profile: Vec<[Expr; 2]>,
    #[serde(default)]
    lattice: Option<[Expr; 3]>,
    #[serde(default)]
    circle_segments: Option<Expr>,
    #[serde(default)]
    nearest_arc_segments: Option<Expr>,
    #[serde(default)]
    tangent_segments: Option<u16>,
    #[serde(default)]
    tangent_arcs: bool,
    #[serde(default)]
    profile_bounds: Option<Box<[Expr; 4]>>,
    #[serde(default)]
    end_radius: Option<Expr>,
    #[serde(default)]
    bounds_array: Option<Box<[Expr; 3]>>,
    #[serde(default)]
    circle: Option<Circle>,
    #[serde(default)]
    from: Expr,
    #[serde(default)]
    to: Expr,
    #[serde(default)]
    allow_surface: bool,
    #[serde(default)]
    no_volume: bool,
    #[serde(default)]
    axis: Option<[[Expr; 2]; 2]>,
    #[serde(default)]
    void: bool,
    #[serde(default)]
    material: String,
    #[serde(default)]
    visible: Option<Expr>,
    #[serde(default)]
    shadow: Option<Box<FormShadow>>,
    #[serde(default)]
    tint: Option<Box<FormTint>>,
    #[serde(default)]
    texture_map: Option<Box<texture::Definition>>,
    #[serde(default)]
    mesh: Arc<Vec<[P3; 3]>>,
    #[serde(default)]
    mesh_transform: Option<Box<[[Expr; 3]; 2]>>,
    #[serde(default)]
    mesh_lift: Option<Box<[Expr; 2]>>,
    #[serde(default)]
    polyhedron: Option<Arc<Polyhedron>>,
    #[serde(default)]
    inscription: Option<Box<Label>>,
    #[serde(default)]
    repeat: Vec<[Expr; 4]>,
    #[serde(default)]
    radial: Option<Box<array::Radial>>,
    #[serde(default)]
    profile_rows: Vec<array::ProfileRow>,
    #[serde(default)]
    transforms: Vec<Transform>,
    #[serde(default)]
    top: Vec<sketch::FormLine>,
    #[serde(default)]
    sweep: Option<forms::Swept>,
    #[serde(default)]
    twist: i32,
    #[serde(default)]
    visibility: Option<Visibility>,
    #[serde(default)]
    cuts: Option<Cuts>,
    #[serde(default)]
    group: String,
    #[serde(default)]
    cut_groups: Vec<String>,
    #[serde(default)]
    reach: Option<cutting::Reach>,
    #[serde(default)]
    inside: bool,
}

impl TryFrom<FormIn> for Form {
    type Error = String;
    fn try_from(f: FormIn) -> Result<Form, String> {
        let mut reach = f.reach;
        let (host, from, to) = match (f.host, f.plane) {
            (Some(_), Some(_)) => return Err("a form takes `host` or `plane` (the shorthand for a datum), not both".into()),
            (Some(host), None) => (host, f.from, f.to),
            (None, None) => (PlaneRef::default(), f.from, f.to),
            // Across x and z it swept along +y; Center (Front/Back)'s normal is -y.
            (None, Some(Plane::Xz)) if f.axis.is_none() && !f.sketch.iter().any(|l| l.axis) => {
                reach = reach.map(cutting::Reach::turned);
                (Plane::Xz.host(), f.to.negated(), f.from.negated())
            }
            (None, Some(plane)) => (plane.host(), f.from, f.to),
        };
        // The shorthands from before sketches add to the sketch what it doesn't have: its profile, its axis.
        let mut lines = f.sketch;
        let profile = usize::from(!f.profile.is_empty()) + usize::from(f.circle.is_some());
        if profile > 1 || (profile == 1 && lines.iter().any(|l| !l.axis)) {
            return Err("a form's profile is its `sketch`, its `profile` or its `circle`, one of them".into());
        }
        if !f.profile.is_empty() {
            lines.splice(0..0, sketch::profile_lines(&f.profile));
        }
        if let Some(c) = &f.circle {
            lines.insert(0, sketch::circle_line(c));
        }
        if let Some(a) = &f.axis {
            if lines.iter().any(|l| l.axis) {
                return Err("a form's axis is its `axis` or its sketch's axis line, one of them".into());
            }
            lines.push(sketch::axis_line(a));
        }
        Ok(Form {
            id: f.id,
            guid: f.guid,
            host,
            sketch: lines,
            lattice: f.lattice,
            circle_segments: f.circle_segments,
            nearest_arc_segments: f.nearest_arc_segments,
            tangent_segments: f.tangent_segments,
            tangent_arcs: f.tangent_arcs,
            profile_bounds: f.profile_bounds,
            end_radius: f.end_radius,
            bounds_array: f.bounds_array,
            from,
            to,
            allow_surface: f.allow_surface,
            no_volume: f.no_volume,
            void: f.void,
            material: f.material,
            visible: f.visible,
            shadow: f.shadow,
            tint: f.tint,
            texture_map: f.texture_map,
            mesh: f.mesh,
            mesh_transform: f.mesh_transform,
            mesh_lift: f.mesh_lift,
            polyhedron: f.polyhedron,
            inscription: f.inscription,
            repeat: f.repeat,
            radial: f.radial,
            profile_rows: f.profile_rows,
            transforms: f.transforms,
            top: f.top,
            sweep: f.sweep,
            twist: f.twist,
            visibility: f.visibility,
            cuts: f.cuts,
            group: f.group,
            cut_groups: f.cut_groups,
            reach,
            inside: f.inside,
        })
    }
}

pub use openarchistudio_oas::{LibrarySource, TransferStatus};

/// A point for snapping on the plan. It draws no ink and is independent of the
/// nine handles of the component's envelope. An omitted ID stays anonymous.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlanPoint {
    pub at: [Expr; 2],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_id: Option<u32>,
    /// An inactive point stays in the definition with its original ID.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub visible: Option<Expr>,
}

/// An active point. Filtering out a hidden point must not renumber the rest.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct PlanSnap {
    pub at: P2,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_id: Option<u32>,
}

/// A display value supplied by a view. The object keeps a numeric
/// fallback for use outside a project.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged, deny_unknown_fields)]
pub enum ViewBinding {
    Library(LibraryBinding),
    Markers { plan: bool, markers: OpeningMarkers },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OpeningMarkers {
    Door,
    Window,
}

impl ViewBinding {
    pub fn library(&self) -> Option<&LibraryBinding> {
        match self {
            Self::Library(field) => Some(field),
            Self::Markers { .. } => None,
        }
    }

    fn valid(&self, fallback: &str) -> bool {
        let Self::Library(field) = self else { return matches!(fallback, "0" | "1") };
        !field.library.is_empty()
            && field.library.encode_utf16().count() <= 512
            && field.revision.encode_utf16().count() <= 512
            && !field.field.is_empty()
            && field.field.len() <= 96
            && matches!(field.kind.as_str(), "integer" | "number" | "yesno" | "angle" | "length")
            && (!field.availability || fallback == "0")
            && fallback.parse::<f64>().is_ok_and(f64::is_finite)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LibraryBinding {
    pub plan: bool,
    pub library: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub revision: String,
    pub field: String,
    pub kind: String,
    /// An unloaded panel can be present in one saved view and absent
    /// from another. Keep the query's success flag separate from zero.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub availability: bool,
}

/// A library object shared by its placements. Variants store overrides of the
/// input defaults. Reference planes and lines constrain the shape.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ObjectDefinition {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    #[serde(alias = "id")]
    pub library_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub library_source: Option<LibrarySource>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub view_bindings: BTreeMap<String, ViewBinding>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    #[serde(alias = "names")]
    pub localized_names: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub adaptive: Option<crate::adaptive::Definition>,
    #[serde(default)]
    pub category: Category,
    /// An annotation object's Scale with View: its millimetres are its paper's and grow with the view (on, the default), or
    /// the model's and stay as they are. Components never read it.
    #[serde(default = "options::yes", skip_serializing_if = "options::is_yes")]
    pub scale_with_view: bool,
    /// An annotation object's Text Upright: its labels stay horizontal when its instance is turned. Off, they turn with it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub text_upright: bool,
    /// An annotation object's Text Rotates: its labels turn with the instance, but a half-turn is flipped back to read.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub text_rotates: bool,
    /// Which fixture or fitting of its category it is (`wc`, `bend`…), one of [`Category::kinds`]: IFC writes its
    /// components' predefined type from it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    /// The IFC class its components came in from a file as, which a generic object's go back out as.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ifc: Option<IfcClass>,
    #[serde(default)]
    #[serde(alias = "inputs")]
    pub parameters: Vec<Parameter>,
    /// Intermediate results its formulas share, worked out in order after its parameters.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub locals: Vec<Local>,
    #[serde(default)]
    #[serde(alias = "variants")]
    pub types: BTreeMap<String, BTreeMap<String, Value>>,
    /// Its reference planes: its three datums first ([`datums`], pinned), then its own. An object read without the datums
    /// gets them.
    #[serde(default = "datums", deserialize_with = "planes::with_datums")]
    pub planes: Vec<RefPlane>,
    /// Its reference lines, each with four planes a form may be drawn on.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lines: Vec<RefLine>,
    #[serde(default)]
    #[serde(alias = "body")]
    pub forms: Vec<Form>,
    /// Its dimensions (F7): between its planes and its extrusions' ends, labelled, locked and EQ, and the locks Align leaves;
    /// what they hold is solved when a type is built (`constraints.rs`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dimensions: Vec<ObjectDimension>,
    /// What its plan draws besides its forms: lines, arcs, labels and dots of its own, in any category.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[serde(alias = "plan")]
    pub symbols: Vec<Symbol>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub plan_points: Vec<PlanPoint>,
    /// How a door's or a window's leaves open, which IFC and schedules say; none, a door swings.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub operation: Option<crate::model::Operation>,
    /// Where it joins a system: an electrical device's load, a switch. At most one is `power`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub connectors: Vec<Connector>,
    /// Revit's Work Plane-Based: its components may be hosted on a reference plane (`Component::host`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub work_plane_based: bool,
    /// Revit's Always Vertical, on by default: a component hosted on a sloped plane stays upright, turning about z only;
    /// off, it tilts with the plane (`Model::component_placement`).
    #[serde(default = "options::yes", skip_serializing_if = "options::is_yes")]
    pub always_vertical: bool,
    /// Revit's Default Elevation, mm: the height over its level a component of an object that isn't work plane-based is
    /// placed at when it is given none.
    #[serde(default, skip_serializing_if = "options::is_zero")]
    pub default_elevation: f64,
    /// Historical metadata retained only when round-tripping an existing project.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub cut_with_voids_when_loaded: bool,
    /// Register this part separately when loading an assembly.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub shared: bool,
    /// The point, in its own axes (mm, numbers or formulas over its length parameters), whose room a component is in; none,
    /// its insertion point's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub room_calculation_point: Option<[Expr; 3]>,
    /// A title block's drawing area, where its sheet's views go: its least and greatest corners in paper mm, numbers or
    /// formulas of its parameters (`Sheet Width`, `Sheet Height`), inside every type's paper (`title_block.rs`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drawing_area: Option<[[Expr; 2]; 2]>,
    /// A title block's sheet prints its standard's folding marks (on, the default); off, none.
    #[serde(default = "options::yes", skip_serializing_if = "options::is_yes")]
    pub folding_marks: bool,
    /// Whether sections cut its forms, over its category's rule ([`ObjectDefinition::cuts_in_views`]); none, the category's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cut_in_views: Option<bool>,
    /// Whether a plan draws a component's forms from above beside its symbols, a yes/no parameter or a formula: an object whose
    /// symbols are its whole plan says 0. None, the placement's representation decides. Without symbols, its forms are its plan.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan_forms: Option<Expr>,
    /// Its OmniClass number and title, which IFC writes as a classification reference.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub omniclass: Option<OmniClass>,
    /// The objects loaded into it (T6a), each its whole definition, carried inside it ([`nested`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[serde(alias = "parts")]
    pub nested: Vec<ObjectPart>,
    /// The instances of its nested objects placed in it, built into its own pieces.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[serde(alias = "placements")]
    pub nested_instances: Vec<PartPlacement>,
    /// The origin the instances placed of it were placed against, in its axes (O1, [`origin`]): its [`ObjectDefinition::origin`] but
    /// in a file of a build that placed every object by its datums, which leaves it out.
    #[serde(default, skip_serializing_if = "PlacedOrigin::datums")]
    pub placed_origin: PlacedOrigin,
    /// The 3D model it was made from (`import_mesh`), which Manage Links lists and `reload_mesh` reads again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<crate::mesh_in::Source>,
    /// Its own text types, by name, as Revit's annotation objects hold theirs: what its texts and labels are lettered in
    /// (`Label::text_type`). A name it hasn't is the project's ([`ObjectDefinition::text_type`]), as an object made before it had any
    /// names one. They stay the object's when it's loaded: the project's text types are never changed by them.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub text_types: BTreeMap<String, crate::text::TextType>,
    /// Its own line styles, line patterns, fill patterns and filled region types, by name, as Revit's object carries them
    /// (`object/styles.rs`): what its symbols are drawn in. Loaded, those its symbols use come into the project where it has
    /// none of their name; where it has, the project's is used, and a warning says so where the object's differs.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub line_styles: BTreeMap<String, crate::lines::LineStyle>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub line_patterns: BTreeMap<String, crate::lines::LinePattern>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub fill_patterns: BTreeMap<String, crate::fills::FillPattern>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub region_types: BTreeMap<String, crate::fills::FilledRegionType>,
    /// Its labels' parts that say nothing show their samples (`LabelPart::sample`): the Object Editor's drawing of it, never a
    /// project's, and never kept in a file.
    #[serde(skip)]
    pub samples: bool,
}

impl Default for ObjectDefinition {
    fn default() -> ObjectDefinition {
        ObjectDefinition {
            library_id: String::new(),
            library_source: None,
            view_bindings: BTreeMap::new(),
            localized_names: BTreeMap::new(),
            adaptive: None,
            category: Category::default(),
            scale_with_view: true,
            text_upright: false,
            text_rotates: false,
            kind: None,
            ifc: None,
            parameters: Vec::new(),
            locals: Vec::new(),
            types: BTreeMap::new(),
            planes: datums(),
            lines: Vec::new(),
            forms: Vec::new(),
            dimensions: Vec::new(),
            symbols: Vec::new(),
            plan_points: Vec::new(),
            operation: None,
            connectors: Vec::new(),
            work_plane_based: false,
            always_vertical: true,
            default_elevation: 0.0,
            cut_with_voids_when_loaded: false,
            shared: false,
            room_calculation_point: None,
            drawing_area: None,
            folding_marks: true,
            cut_in_views: None,
            plan_forms: None,
            omniclass: None,
            nested: Vec::new(),
            nested_instances: Vec::new(),
            placed_origin: PlacedOrigin::default(),
            source: None,
            text_types: BTreeMap::new(),
            line_styles: BTreeMap::new(),
            line_patterns: BTreeMap::new(),
            fill_patterns: BTreeMap::new(),
            region_types: BTreeMap::new(),
            samples: false,
        }
    }
}

/// The IFC class a product came in as, which a generic object remembers (OpenArchiStudio has no element for it): the class as STEP
/// writes it (`IFCPLATE`), its predefined type (`CURTAIN_PANEL`), and the object type that says what it is where its predefined
/// type is `USERDEFINED` or its type object is named otherwise.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IfcClass {
    pub class: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub predefined: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub object_type: Option<String>,
}

/// The longest IFC class or predefined type an object remembers: IFC's longest are half of it.
pub const MAX_IFC_NAME: usize = 64;

impl IfcClass {
    /// IFC4 occurrence attributes for a remembered or assigned class.
    pub fn product(&self) -> (Cow<'static, str>, Cow<'static, str>, Option<Cow<'static, str>>) {
        let object = self.object_type.clone().map(Cow::Owned);
        match crate::ifc::classes::class(&self.class) {
            Some(c) if c.3.is_empty() => (c.0.into(), "".into(), object),
            Some(c) => {
                let p = self.predefined.as_deref().filter(|p| crate::ifc::classes::takes(c, p)).unwrap_or("NOTDEFINED");
                (c.0.into(), format!(".{p}.").into(), object)
            }
            None => ("IFCBUILDINGELEMENTPROXY".into(), ".USERDEFINED.".into(), Some(object.unwrap_or_else(|| self.class.clone().into()))),
        }
    }

    /// As IFC writes it: the class and the predefined type in capitals, whatever case they were typed in.
    pub fn written(mut self) -> IfcClass {
        self.class = self.class.trim().to_ascii_uppercase();
        self.predefined = self.predefined.map(|p| p.trim().trim_matches('.').to_ascii_uppercase());
        self
    }

    /// Why it isn't one IFC can write, if it isn't: a class `IFC` and capitals or digits, a predefined type of capitals, digits
    /// and `_`, an object type of text.
    pub fn check(&self) -> Result<(), String> {
        let name = |what: &str, v: &str, ok: &dyn Fn(char) -> bool| {
            let shown: String = v.chars().take(40).collect();
            if v.is_empty() || v.len() > MAX_IFC_NAME || !v.chars().all(ok) {
                Err(format!("`ifc` `{what}` `{shown}`: IFC's names are capitals, digits and `_`, up to {MAX_IFC_NAME}"))
            } else {
                Ok(())
            }
        };
        name("class", &self.class, &|c| c.is_ascii_uppercase() || c.is_ascii_digit())?;
        if !self.class.starts_with("IFC") {
            return Err(format!("`ifc` `class` `{}`: an IFC class starts with `IFC` (`IFCPLATE`)", self.class));
        }
        if let Some(p) = &self.predefined {
            name("predefined", p, &|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')?;
        }
        if let Some(o) = &self.object_type
            && (o.trim().is_empty() || o.chars().count() > MAX_TEXT || o.chars().any(char::is_control))
        {
            return Err(format!("`ifc` `object_type`: text of 1 to {MAX_TEXT} characters on one line"));
        }
        Ok(())
    }
}

/// A parameter's value, worked out: a number (yes/no, 1 or 0), or a material's name.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Val {
    Number(f64),
    Text(String),
}

/// A form's solid in the object's own axes: its triangles, its caps' first; its outline seen from
/// above, from its bottom to its top, what it's made of; a round one's sides read as one surface.
#[derive(Clone, Debug, PartialEq)]
pub struct Piece {
    pub tris: Vec<[P3; 3]>,
    pub caps: usize,
    /// An open face has area but no volume and cannot close a cut.
    pub surface: bool,
    /// Whether schedules leave its volume out ([`Form::no_volume`]).
    pub no_volume: bool,
    pub outline: Vec<P2>,
    /// The holes in its outline seen from above (F6: a sweep round a closed path on a level plane), each clockwise.
    pub holes: Vec<Vec<P2>>,
    pub bottom: f64,
    pub top: f64,
    pub material: String,
    pub round: bool,
    /// Its form's Visibility Settings (and a nested instance's over them): where views draw it. None, as a file of 17 drew it.
    pub vis: Option<Visibility>,
    pub shadow: visibility::Shadow,
    pub tint: Option<Tint>,
    pub texture_map: Option<Box<texture::Mapping>>,
    /// Which of its type's layers it is, a shell's; none for an object's.
    pub layer: Option<usize>,
}

impl Piece {
    /// Whether schedules count its volume.
    pub fn fills(&self) -> bool {
        !self.surface && !self.no_volume
    }
}

/// Where one form lies before any void cuts it: its box in the object's own axes (x along a
/// component's angle, y to its left, z up from its base), which is all a warning about where a form
/// stands needs. [`ObjectDefinition::shapes`] works them out, one per form that builds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shape {
    /// Its place in [`ObjectDefinition::forms`], counting from zero.
    pub index: usize,
    pub void: bool,
    pub min: P3,
    pub max: P3,
}

impl Shape {
    /// The box round `tris`, form `index`'s; none for no triangles.
    fn of(index: usize, void: bool, tris: &[[P3; 3]]) -> Option<Shape> {
        let mut min = [f64::INFINITY; 3];
        let mut max = [f64::NEG_INFINITY; 3];
        for p in tris.iter().flatten() {
            for k in 0..3 {
                min[k] = min[k].min(p[k]);
                max[k] = max[k].max(p[k]);
            }
        }
        (min[0].is_finite() && max[0].is_finite()).then_some(Shape { index, void, min, max })
    }

    /// Whether it and `other` overlap where all three of them have substance: strictly, a face
    /// touching another's is no overlap, so a void grazing a form cuts nothing.
    pub fn over(&self, other: &Shape) -> bool {
        (0..3).all(|k| self.min[k] < other.max[k] && other.min[k] < self.max[k])
    }

    /// Whether it lies wholly outside `x` wide each way and `z` tall from `low` up: the box a door's
    /// or a window's opening fills.
    pub fn outside(&self, half_width: f64, low: f64, high: f64) -> bool {
        self.max[0] < -half_width || self.min[0] > half_width || self.max[2] < low || self.min[2] > high
    }
}

/// Sides a circle's profile is drawn with.
const SEGMENTS: usize = 32;

/// Degrees a symbol's arc turns between the corners it is drawn with.
const ARC_STEP: f64 = 3.75;

/// Corners a face read from a file is cut into ears with.
pub const MAX_PROFILE: usize = 64;

/// Formulas one may take from in a row: `A` from `B` from `C`…
pub const MAX_CHAIN: usize = 16;

/// Triangles an object's variants may build together.
pub const MAX_BUILT: usize = 400_000;

pub use openarchistudio_oas::{MAX_FORMS, MAX_LINE_POINTS, MAX_LOCALS, MAX_PARAMETERS, MAX_SYMBOLS, MAX_TEXT_TYPES};

pub const MAX_CONNECTORS: usize = 8;

/// The highest voltage and load a connector may hold: far past any real device, short of overflow.
pub const MAX_VOLTAGE: f64 = 1.0e5;

pub const MAX_LOAD_VA: f64 = 1.0e9;

pub const MAX_TYPES: usize = 1000;

pub use openarchistudio_oas::formula::{MAX_FORMULA, Node, eval, names};
use openarchistudio_oas::formula::{evaluate_node, operands, parse, unit_word, worked};

/// Whether `name` is one a formula can say: a letter or `_` first, then letters, digits, `_` and
/// spaces, none at its end; up to `MAX_TEXT` long.
pub fn nameable(name: &str) -> bool {
    name.chars().next().is_some_and(|c| c.is_alphabetic() || c == '_')
        && name.chars().all(|c| c.is_alphanumeric() || c == '_' || c == ' ')
        && !name.ends_with(' ')
        && name.chars().count() <= MAX_TEXT
}

/// Why a formula can't say `name`, which none of `parameters` is named, in Revit's words: names are case sensitive, so one that
/// differs from a parameter's in case only is offered.
pub fn not_a_parameter(name: &str, parameters: &[Parameter]) -> String {
    let lower = name.to_lowercase();
    invalid_parameter(name, parameters.iter().find(|p| p.name.to_lowercase() == lower))
}

fn invalid_parameter(name: &str, near: Option<&Parameter>) -> String {
    let near = near.map(|p| format!(" (the object has `{}`)", p.name)).unwrap_or_default();
    format!("the following is not a valid parameter: {name}. Note that parameter names are case sensitive{near}.")
}

/// A stored value read as parameter `p` holds it.
pub fn read(p: &Parameter, v: &Value) -> Result<Val, String> {
    if let Some(input) = &p.input {
        input.accepts(&p.name, v)?;
    }
    let bad = |what: &str| format!("parameter `{}` holds {what}, not {v}", p.name);
    match p.kind {
        Kind::Material | Kind::LineStyle | Kind::FillPattern => match v {
            Value::String(s) => Ok(Val::Text(s.clone())),
            Value::Null => Ok(Val::Text(String::new())),
            _ => Err(bad(&format!("{}'s name", p.kind.said()))),
        },
        Kind::YesNo => match v {
            Value::Bool(b) => Ok(Val::Number(f64::from(*b))),
            Value::Null => Ok(Val::Number(0.0)),
            v => v.as_f64().filter(|x| x.is_finite()).map(|x| Val::Number(f64::from(x != 0.0))).ok_or_else(|| bad("yes or no")),
        },
        Kind::Length | Kind::Number | Kind::Angle | Kind::Area | Kind::Volume => match v {
            Value::Null => Ok(Val::Number(0.0)),
            v => v.as_f64().filter(|x| x.is_finite()).map(Val::Number).ok_or_else(|| bad("a number")),
        },
        Kind::Integer => match v {
            Value::Null => Ok(Val::Number(0.0)),
            v => v
                .as_f64()
                .filter(|x| x.is_finite() && x.fract() == 0.0 && x.abs() <= MAX_INTEGER)
                .map(Val::Number)
                .ok_or_else(|| bad("a whole number")),
        },
        Kind::Text | Kind::Url => {
            let (most, what) = if p.kind == Kind::Url { (MAX_URL, "a URL") } else { (MAX_TEXT, "text") };
            match v {
                Value::Null => Ok(Val::Text(String::new())),
                Value::String(t) if t.chars().count() <= most && !t.chars().any(char::is_control) => Ok(Val::Text(t.clone())),
                _ => Err(format!("parameter `{}` holds {what} on one line, up to {most} characters, not {v}", p.name)),
            }
        }
        // None is chosen until nested objects exist.
        Kind::ObjectVariant => match v {
            Value::Null => Ok(Val::Text(String::new())),
            _ => Err(format!("parameter `{}` is a variant parameter, which holds no value until nested objects exist, not {v}", p.name)),
        },
    }
}

/// The largest whole number an integer parameter holds: past it, a float no longer counts every one.
pub const MAX_INTEGER: f64 = 9_007_199_254_740_992.0;

/// `formula` with every name in it that is `from` said `to` instead: names as the formula reader reads them (a name may hold
/// spaces, so `Door Width` is not `Width`), and never a function's.
pub fn renamed_in_formula(formula: &str, from: &str, to: &str) -> String {
    let chars: Vec<char> = formula.chars().collect();
    let mut out = String::with_capacity(formula.len());
    let mut at = 0;
    while let Some(&c) = chars.get(at) {
        if c.is_ascii_digit() || c == '.' {
            // A number, with its exponent: `1e6` holds no name `e6`.
            let start = at;
            while chars.get(at).is_some_and(|c| c.is_ascii_digit() || *c == '.') {
                at += 1;
            }
            if chars.get(at).is_some_and(|c| matches!(c, 'e' | 'E')) {
                let sign = usize::from(chars.get(at + 1).is_some_and(|c| matches!(c, '+' | '-')));
                if chars.get(at + 1 + sign).is_some_and(char::is_ascii_digit) {
                    at += 1 + sign;
                    while chars.get(at).is_some_and(char::is_ascii_digit) {
                        at += 1;
                    }
                }
            }
            // Its unit, which is no name: `2 m` holds no parameter `m`.
            let mut end = at;
            while chars.get(end).is_some_and(|c| c.is_whitespace()) {
                end += 1;
            }
            if let Some(len) = unit_word(&chars[end..]) {
                at = end + len;
            }
            out.extend(&chars[start..at]);
        } else if c.is_alphabetic() || c == '_' {
            let start = at;
            while chars.get(at).is_some_and(|c| c.is_alphanumeric() || *c == '_' || *c == ' ') {
                at += 1;
            }
            let run: String = chars[start..at].iter().collect();
            let name = run.trim_end();
            let call = chars[at..].iter().find(|c| !c.is_whitespace()) == Some(&'(');
            if name == from && !call {
                out.push_str(to);
                out.push_str(&run[name.len()..]);
            } else {
                out.push_str(&run);
            }
        } else {
            out.push(c);
            at += 1;
        }
    }
    out
}

/// A label's `value` with each `{from}` said `{to}`.
fn renamed_in_label(value: &str, from: &str, to: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut rest = value;
    while let Some(open) = rest.find('{') {
        let Some(close) = rest[open..].find('}').map(|c| c + open) else { break };
        out.push_str(&rest[..=open]);
        let inner = &rest[open + 1..close];
        let (name, spec) = field(inner);
        if name == from {
            out.push_str(to);
            if let Some(spec) = spec {
                out.push(':');
                out.push_str(spec);
            }
        } else {
            out.push_str(inner);
        }
        out.push('}');
        rest = &rest[close + 1..];
    }
    out.push_str(rest);
    out
}

impl ObjectDefinition {
    /// Whether it is a two-dimensional annotation object, drawn on sheets and flat views.
    pub fn is_annotation(&self) -> bool {
        self.category.is_annotation()
    }

    /// Whether it is two-dimensional on paper: an annotation object or a title block ([`Category::is_paper`]).
    pub fn is_paper(&self) -> bool {
        self.category.is_paper()
    }

    /// Whether `name` is one its formulas and labels may say though it isn't one of its parameters: a door's or a window's
    /// Wall Thickness, and a title block's sheet and project parameters ([`title_block::BUILT_IN`]).
    pub fn built_in(&self, name: &str) -> bool {
        (self.category.hosted() && name == WALL) || (self.is_title_block() && title_block::is_built_in(name))
    }

    /// Whether its formulas and labels may say `name`: one of its parameters, or one it works out ([`ObjectDefinition::built_in`]).
    pub fn reads(&self, name: &str) -> bool {
        self.parameters.iter().any(|p| p.name == name) || self.built_in(name) || self.locals.iter().any(|l| l.name == name)
    }

    /// Whether its millimetres are its paper's or the model's.
    pub fn space(&self) -> Space {
        if self.is_paper() { Space::Annotation } else { Space::Model }
    }

    /// Each material, line style and fill pattern it names, given to `f` with its kind, which may put another in its place: the
    /// values its parameters of those kinds have, its types' values of them, its forms' materials, and its symbols' line
    /// styles and patterns (one that names such a parameter, or a choice of one, names nothing of the project's).
    pub fn library_refs_mut(&mut self, f: &mut dyn FnMut(&crate::library::Kind, &mut String)) {
        use crate::library::Kind as Entry;
        let params: BTreeMap<String, Entry> =
            self.parameters.iter().filter_map(|p| p.kind.entry().map(|kind| (p.name.clone(), kind))).collect();
        for p in &mut self.parameters {
            if let (Some(kind), Value::String(name)) = (p.kind.entry(), &mut p.value) {
                f(&kind, name);
            }
        }
        for (k, v) in self.types.values_mut().flatten() {
            if let (Some(kind), Value::String(name)) = (params.get(k), v) {
                f(kind, name);
            }
        }
        if let Some(d) = &mut self.adaptive {
            let made = |name: &String| !name.is_empty() && params.get(name) != Some(&Entry::Material);
            for node in d.nodes.iter_mut().filter(|n| n.is_form() && made(&n.appearance.material)) {
                f(&Entry::Material, &mut node.appearance.material);
            }
        }
        let choices: BTreeMap<&str, Entry> =
            self.locals.iter().filter_map(|l| Some((l.name.as_str(), l.kind.chosen()?.entry()?))).collect();
        let own =
            |kind: &Entry, name: &String| !name.is_empty() && params.get(name) != Some(kind) && choices.get(name.as_str()) != Some(kind);
        for form in self.forms.iter_mut().filter(|x| own(&Entry::Material, &x.material)) {
            f(&Entry::Material, &mut form.material);
        }
        for symbol in &mut self.symbols {
            if let Some(name) = symbol.style.as_mut().filter(|name| own(&Entry::LineStyle, name)) {
                f(&Entry::LineStyle, name);
            }
            let pattern = symbol.fill.as_mut().and_then(|fill| fill.pattern.as_mut());
            if let Some(name) = pattern.filter(|name| own(&Entry::FillPattern, name)) {
                f(&Entry::FillPattern, name);
            }
        }
        // Its nested objects' own, at every depth, and what its instances name that is no parameter of its.
        for i in 0..self.nested_instances.len() {
            let named = self.instance_entries(i);
            for (k, e) in self.nested_instances[i].params.iter_mut() {
                if let Expr::Formula(name) = e
                    && let Some(kind) = named.get(k)
                    && params.get(name) != Some(kind)
                {
                    f(kind, name);
                }
            }
        }
        for n in &mut self.nested {
            n.object.library_refs_mut(f);
        }
    }

    /// The parameters nested instance `i` sets that name something of the project's, each with what.
    fn instance_entries(&self, i: usize) -> BTreeMap<String, crate::library::Kind> {
        let Some(inst) = self.nested_instances.get(i) else { return BTreeMap::new() };
        let Some(n) = self.nested_object(&inst.object) else { return BTreeMap::new() };
        let kind = |name: &String| n.object.parameters.iter().find(|p| p.name == *name).and_then(|p| p.kind.entry());
        inst.params.keys().filter_map(|name| kind(name).map(|kind| (name.clone(), kind))).collect()
    }

    /// The parameters nested instance `i` sets that are its object's materials.
    fn instance_materials(&self, i: usize) -> Vec<String> {
        let Some(inst) = self.nested_instances.get(i) else { return Vec::new() };
        let Some(n) = self.nested_object(&inst.object) else { return Vec::new() };
        inst.params.keys().filter(|k| n.object.material_parameter(k)).cloned().collect()
    }

    /// Parameter `old` named `new` everywhere the object names it: the parameter itself, its types' values, and every
    /// formula and reference to it (the parameters' formulas, the forms' sizes, materials and `visible`, the symbols' sizes,
    /// `visible` and `{label}` text, the connectors' values, and the adaptive definition's formulas and forms' materials:
    /// [`crate::adaptive::Definition::rename_parameter`]). Every part of an object that holds a formula or names a
    /// parameter must be walked here, so a rename never leaves one behind: a new such part adds its arm. The library
    /// entry (its GUID) and the components' values are the model's to follow (`Library::renamed`).
    pub fn rename_parameter(&mut self, old: &str, new: &str) {
        if let Some(binding) = self.view_bindings.remove(old) {
            self.view_bindings.insert(new.to_owned(), binding);
        }
        // Adaptive: every formula of its points and forms (what "=" ties to a parameter), and its forms made of a material
        // parameter.
        let material = self.material_parameter(old);
        let entry = self.parameters.iter().find(|p| p.name == old).map(|p| p.kind);
        if let Some(d) = &mut self.adaptive {
            d.rename_parameter(old, new, material, &|f| renamed_in_formula(f, old, new));
        }
        let mut expr = |e: &mut Expr| {
            if let Expr::Formula(f) = e {
                *f = renamed_in_formula(f, old, new);
            }
        };
        for p in &mut self.parameters {
            if p.name == old {
                p.name = new.to_string();
            }
            if let Some(f) = &mut p.formula {
                *f = renamed_in_formula(f, old, new);
            }
            if let Some(input) = &mut p.input {
                input.conditions_mut().for_each(&mut expr);
            }
        }
        for local in &mut self.locals {
            expr(&mut local.formula);
            if let Some(m) = &mut local.measure {
                if m.input == old {
                    m.input = new.to_owned();
                }
                expr(&mut m.bold);
                expr(&mut m.italic);
            }
        }
        for values in self.types.values_mut() {
            if let Some(v) = values.remove(old) {
                values.insert(new.to_string(), v);
            }
        }
        for form in &mut self.forms {
            form.all_lines_mut().flat_map(sketch::FormLine::exprs_mut).for_each(&mut expr);
            [&mut form.from, &mut form.to].into_iter().for_each(&mut expr);
            form.visible.iter_mut().for_each(&mut expr);
            if let Some(t) = form.tint.as_deref_mut() {
                t.rgb.iter_mut().flatten().chain(&mut t.transparency).chain(&mut t.pen).chain(&mut t.enabled).for_each(&mut expr);
            }
            if let Some(map) = form.texture_map.as_mut() {
                map.exprs_mut().for_each(&mut expr);
            }
            if let Some(FormShadow::Conditional { cast_formula, receive_formula }) = form.shadow.as_deref_mut() {
                expr(cast_formula);
                expr(receive_formula);
            }
            form.lattice.iter_mut().flatten().for_each(&mut expr);
            form.circle_segments.iter_mut().for_each(&mut expr);
            form.nearest_arc_segments.iter_mut().for_each(&mut expr);
            form.end_radius.iter_mut().for_each(&mut expr);
            if let Some(transform) = &mut form.mesh_transform {
                transform.iter_mut().flatten().for_each(&mut expr);
            }
            if let Some(lift) = &mut form.mesh_lift {
                lift.iter_mut().for_each(&mut expr);
            }
            if let Some(polyhedron) = &mut form.polyhedron {
                Arc::make_mut(polyhedron).points.iter_mut().flatten().for_each(&mut expr);
            }
            form.repeat.iter_mut().flatten().for_each(&mut expr);
            form.profile_rows.iter_mut().flat_map(array::ProfileRow::exprs_mut).for_each(&mut expr);
            if let Some(radial) = &mut form.radial {
                expr(&mut radial.count);
                radial.step.exprs_mut().for_each(&mut expr);
            }
            form.transforms.iter_mut().flat_map(Transform::exprs_mut).for_each(&mut expr);
            if let Some(bounds) = &mut form.profile_bounds {
                bounds.iter_mut().for_each(&mut expr);
            }
            if let Some(array) = &mut form.bounds_array {
                array.iter_mut().for_each(&mut expr);
            }
            if form.material == old {
                form.material = new.to_string();
            }
        }
        let signs = self.symbols.iter_mut().filter_map(|s| s.text.as_mut());
        let reliefs = self.forms.iter_mut().filter_map(|f| f.inscription.as_deref_mut());
        for l in signs.chain(reliefs) {
            l.at.iter_mut()
                .chain([&mut l.height])
                .chain(l.wrap.iter_mut())
                .chain(l.angle.iter_mut())
                .chain(l.overrides.iter_mut().flat_map(|o| o.exprs_mut()))
                .for_each(&mut expr);
            if !l.runs.is_empty() {
                l.runs = runs_after_fields(l, |field| Ok(renamed_in_label(field, old, new))).unwrap_or_else(|_| l.runs.clone());
            }
            l.value = renamed_in_label(&l.value, old, new);
            for c in l.overrides.iter_mut().flat_map(|o| o.choices.values_mut()) {
                c.yes = renamed_in_label(&c.yes, old, new);
                c.no = renamed_in_label(&c.no, old, new);
            }
            for p in l.parts.iter_mut().filter(|p| p.parameter == old) {
                p.parameter = new.to_string();
            }
        }
        self.plan_points.iter_mut().flat_map(|point| point.at.iter_mut().chain(&mut point.visible)).for_each(&mut expr);
        for sym in &mut self.symbols {
            sym.line.iter_mut().flatten().for_each(&mut expr);
            if let Some(a) = &mut sym.arc {
                a.centre.iter_mut().chain([&mut a.radius, &mut a.from, &mut a.to]).for_each(&mut expr);
            }
            if let Some(d) = &mut sym.dot {
                d.centre.iter_mut().chain([&mut d.radius]).for_each(&mut expr);
            }
            if let Some(f) = &mut sym.fill {
                f.exprs_mut().for_each(&mut expr);
                if let Some(name) = f.pattern.as_mut().filter(|name| *name == old && entry == Some(Kind::FillPattern)) {
                    *name = new.to_string();
                }
            }
            if let Some(name) = sym.style.as_mut().filter(|name| *name == old && entry == Some(Kind::LineStyle)) {
                *name = new.to_string();
            }
            sym.visible.iter_mut().chain(&mut sym.pen).chain(&mut sym.order).chain(sym.repeat.iter_mut().flatten()).for_each(&mut expr);
        }
        self.room_calculation_point.iter_mut().flatten().chain(&mut self.plan_forms).for_each(&mut expr);
        self.drawing_area.iter_mut().flatten().flatten().for_each(&mut expr);
        for d in &mut self.dimensions {
            if d.label.as_deref() == Some(old) {
                d.label = Some(new.to_string());
            }
        }
        // A pivot's angle (F7d).
        for piv in self.lines.iter_mut().filter_map(|l| l.pivot.as_mut()).chain(self.planes.iter_mut().filter_map(|p| p.pivot.as_mut())) {
            if piv.parameter.as_deref() == Some(old) {
                piv.parameter = Some(new.to_string());
            }
        }
        // Its nested instances' places and the host parameters their "=" names: a word parameter's by its whole name.
        for i in 0..self.nested_instances.len() {
            let words: Vec<String> = self.instance_words(&self.nested_instances[i]).into_iter().map(String::from).collect();
            let inst = &mut self.nested_instances[i];
            inst.at.iter_mut().chain([&mut inst.offset, &mut inst.angle]).chain(inst.visible.iter_mut()).for_each(&mut expr);
            for (k, e) in inst.params.iter_mut() {
                match e {
                    Expr::Formula(f) if words.contains(k) => {
                        if f == old {
                            *f = new.to_string();
                        }
                    }
                    e => expr(e),
                }
            }
        }
        for c in &mut self.connectors {
            [&mut c.voltage, &mut c.power_factor].into_iter().for_each(&mut expr);
            match &mut c.load_va {
                Load::One(e) => expr(e),
                Load::PerPhase(es) => es.iter_mut().for_each(&mut expr),
            }
        }
    }

    /// Whether `name` is one of its material parameters.
    pub fn material_parameter(&self, name: &str) -> bool {
        self.parameters.iter().any(|p| p.name == name && p.kind == Kind::Material)
    }

    /// Whether a form that says `name` takes the material the inputs give or choose, so it is no material's own name.
    fn names_material(&self, name: &str) -> bool {
        self.chooses(Kind::Material, name)
    }

    /// Whether `name` is one of its parameters of `kind`, or a choice of one, so it is no name of the project's.
    fn chooses(&self, kind: Kind, name: &str) -> bool {
        self.parameters.iter().any(|p| p.name == name && p.kind == kind)
            || self.locals.iter().any(|l| l.name == name && l.kind.chosen() == Some(kind))
    }

    /// The line style or the fill pattern a symbol that says `name` has with `values`; none for one of no name.
    fn drawn_in<'a>(&self, kind: Kind, name: &'a str, values: &'a BTreeMap<String, Val>) -> Option<&'a str> {
        let other = || self.parameters.iter().any(|p| p.name == name && p.kind != kind);
        let own = match values.get(name) {
            Some(Val::Text(own)) if !other() => own,
            // A choice that these inputs don't come to.
            None if self.chooses(kind, name) => "",
            _ => name,
        };
        Some(own).filter(|own| !own.is_empty())
    }

    /// The materials it names: its material parameters' values, its types', and its forms' own.
    pub fn materials(&self) -> Vec<&str> {
        let mut out = Vec::new();
        for p in self.parameters.iter().filter(|p| p.kind == Kind::Material) {
            out.extend(p.value.as_str());
            out.extend(self.types.values().filter_map(|t| t.get(&p.name)).filter_map(Value::as_str));
        }
        out.extend(self.forms.iter().filter(|f| !self.names_material(&f.material)).map(|f| f.material.as_str()));
        if let Some(d) = &self.adaptive {
            out.extend(
                d.nodes
                    .iter()
                    .filter(|n| n.is_form() && !self.material_parameter(&n.appearance.material))
                    .map(|n| n.appearance.material.as_str()),
            );
        }
        for (i, inst) in self.nested_instances.iter().enumerate() {
            let materials = self.instance_materials(i);
            for (k, e) in &inst.params {
                if let Expr::Formula(m) = e
                    && materials.contains(k)
                    && !self.material_parameter(m)
                {
                    out.push(m.as_str());
                }
            }
        }
        for n in &self.nested {
            out.extend(n.object.materials());
        }
        out.retain(|m| !m.is_empty());
        out
    }

    /// Material `from`, renamed `to` wherever it names it.
    pub fn rename_material(&mut self, from: &str, to: &str) {
        let params: Vec<String> = self.parameters.iter().filter(|p| p.kind == Kind::Material).map(|p| p.name.clone()).collect();
        let swap = |v: &mut Value| {
            if v.as_str() == Some(from) {
                *v = Value::String(to.into());
            }
        };
        self.parameters.iter_mut().filter(|p| p.kind == Kind::Material).for_each(|p| swap(&mut p.value));
        self.types.values_mut().flat_map(|t| t.iter_mut()).filter(|(k, _)| params.contains(k)).for_each(|(_, v)| swap(v));
        if let Some(d) = &mut self.adaptive {
            for node in d.nodes.iter_mut().filter(|n| n.appearance.material == from && !params.contains(&n.appearance.material)) {
                node.appearance.material = to.into();
            }
        }
        let choice = self.locals.iter().any(|l| l.name == from && !l.kind.is_number());
        self.forms
            .iter_mut()
            .filter(|f| f.material == from && !choice && !params.contains(&f.material))
            .for_each(|f| f.material = to.into());
        for i in 0..self.nested_instances.len() {
            let materials = self.instance_materials(i);
            for (k, e) in self.nested_instances[i].params.iter_mut() {
                if let Expr::Formula(m) = e
                    && materials.contains(k)
                    && m == from
                    && !params.contains(m)
                {
                    *m = to.into();
                }
            }
        }
        for n in &mut self.nested {
            n.object.rename_material(from, to);
        }
    }

    /// Its parameters' values for type `type_name`, a component's `instance` values over them, and
    /// its formulas worked out; a hosted object's in a wall of the usual thickness.
    pub fn values(&self, type_name: &str, instance: &BTreeMap<String, Value>) -> Result<BTreeMap<String, Val>, String> {
        self.values_in(type_name, instance, DEFAULT_WALL)
    }

    /// [`ObjectDefinition::values`], with a hosted object's wall `wall` mm thick: what its formulas read as `Wall Thickness`.
    pub fn values_in(&self, type_name: &str, instance: &BTreeMap<String, Value>, wall: f64) -> Result<BTreeMap<String, Val>, String> {
        self.values_seeded(type_name, instance, wall, &BTreeMap::new())
    }

    /// [`ObjectDefinition::values_in`], with `seeds` taken as some of its parameters' values over its type's and its own: what a host's
    /// nested instance sets them to (Revit's "=" on a nested object's parameters).
    pub fn values_seeded(
        &self,
        type_name: &str,
        instance: &BTreeMap<String, Value>,
        wall: f64,
        seeds: &BTreeMap<String, Val>,
    ) -> Result<BTreeMap<String, Val>, String> {
        self.values_indexed(type_name, instance, wall, seeds, &self.parameters_by_name(), (&mut HashMap::new(), None))
    }

    /// Keep the first match even for an object still being checked for duplicate names.
    fn parameters_by_name(&self) -> HashMap<&str, &Parameter> {
        let mut parameters = HashMap::with_capacity(self.parameters.len());
        for p in &self.parameters {
            parameters.entry(p.name.as_str()).or_insert(p);
        }
        parameters
    }

    fn values_indexed<'a>(
        &'a self,
        type_name: &str,
        instance: &BTreeMap<String, Value>,
        wall: f64,
        seeds: &BTreeMap<String, Val>,
        parameters: &HashMap<&str, &Parameter>,
        (read, prepared): Expressions<'a, '_>,
    ) -> Result<BTreeMap<String, Val>, String> {
        let done = self.resolved_values(type_name, instance, wall, seeds, parameters, (read, prepared))?;
        // Check the final placement, including inherited inputs whose limits
        // changed indirectly. An edit may change a limit and its value together.
        for p in &self.parameters {
            let Some(input) = p.input.as_ref() else { continue };
            if let Some(test) = &input.valid_if
                && number(test, &done, read).map_err(|why| format!("{}: valid_if: {why}", p.name))? == 0.
            {
                return Err(format!("invalid combination of inputs for {}", p.name));
            }
            // A nested instance supplies already typed values. These bypass
            // read(), which normally enforces the static bounds.
            let supplied = (input.min.is_some() || input.max.is_some()) && seeds.contains_key(&p.name);
            if supplied || input.dynamic_range() {
                let range = input.range(&done, read).map_err(|why| format!("{}: {why}", p.name))?;
                let Some(&Val::Number(x)) = done.get(&p.name) else { return Err(format!("invalid range for {}", p.name)) };
                range.check(&p.name, Some(x))?;
            }
        }
        Ok(done)
    }

    fn resolved_values<'a>(
        &'a self,
        type_name: &str,
        instance: &BTreeMap<String, Value>,
        wall: f64,
        seeds: &BTreeMap<String, Val>,
        parameters: &HashMap<&str, &Parameter>,
        (read, prepared): Expressions<'a, '_>,
    ) -> Result<BTreeMap<String, Val>, String> {
        let set = self.types.get(type_name).ok_or_else(|| {
            let names: Vec<&str> = self.types.keys().map(String::as_str).collect();
            format!("type `{type_name}` doesn't exist (there are: {})", names.join(", "))
        })?;
        let mut done = BTreeMap::new();
        if self.category.hosted() {
            done.insert(WALL.to_string(), Val::Number(wall));
        }
        done.extend(seeds.iter().map(|(k, v)| (k.clone(), v.clone())));
        let seeded = done.clone();
        for p in &self.parameters {
            self.resolve(&p.name, parameters, set, instance, &mut done, &mut Vec::new())?;
        }
        let folds = fold::Budget::new();
        self.work_out_locals(&mut done, &folds, read, prepared)?;
        // A reporting parameter a dimension measures is what it measures, and the formulas that read it are worked out again
        // over it; no label reads one (`check_dimensions`), so the dimensions come out the same.
        let reported = self.reported(&done);
        if !reported.is_empty() {
            done = seeded;
            done.extend(reported.into_iter().map(|(name, v)| (name, Val::Number(v))));
            for p in &self.parameters {
                self.resolve(&p.name, parameters, set, instance, &mut done, &mut Vec::new())?;
            }
            self.work_out_locals(&mut done, &folds, read, prepared)?;
        }
        if !done.contains_key(OPENING_AREA) {
            let area = self.host_void_area(&done).or_else(|| {
                // A door or a window with no void of its own takes the rectangle of its Width and Height from the wall.
                self.category.hosted().then(|| match (done.get(WIDTH), done.get(HEIGHT)) {
                    (Some(Val::Number(w)), Some(Val::Number(h))) => w * h,
                    _ => 0.0,
                })
            });
            if let Some(area) = area.filter(|a| a.is_finite() && *a > 0.0) {
                done.insert(OPENING_AREA.to_string(), Val::Number(area));
            }
        }
        Ok(done)
    }

    /// Its [`Local`]s' values, into `done`. One that doesn't come to a number for these inputs is left out, as a branch the
    /// inputs don't take may divide by nothing: only a formula that reads it then fails.
    /// A fold is an explicit computation. Errors in an executed step or
    /// its resource limits must reach the edit, even if a later arm hides it.
    fn work_out_locals<'a>(
        &'a self,
        done: &mut BTreeMap<String, Val>,
        folds: &fold::Budget,
        read: &mut HashMap<&'a str, Result<Node, String>>,
        prepared: Option<&PreparedLocals>,
    ) -> Result<(), String> {
        for (index, local) in self.locals.iter().enumerate() {
            if let Expr::Formula(f) = &local.formula
                && fold::called(f)
            {
                if !local.kind.is_number() || local.measure.is_some() {
                    return Err(format!("local `{}`: fold requires a numeric result without a text measurement", local.name));
                }
                let result = fold::evaluate(f, done, folds).map_err(|why| format!("local `{}`: {why}", local.name))?;
                done.insert(local.name.clone(), result);
                continue;
            }
            let value = match local.kind {
                LocalKind::Number => numeric(&local.formula, done, read, prepared.map(|p| (p, index))).and_then(|height| {
                    let Some(m) = &local.measure else { return Ok(Val::Number(height)) };
                    let Some(Val::Text(text)) = done.get(&m.input) else { return Err("missing measured text".into()) };
                    let t = crate::text::TextType {
                        font: m.font.clone(),
                        size: height,
                        bold: number(&m.bold, done, read)? != 0.,
                        italic: number(&m.italic, done, read)? != 0.,
                        ..Default::default()
                    };
                    let width = crate::text::note_layout(&t, text, false, &[]).width;
                    if height > 0. && width.is_finite() { Ok(Val::Number(width)) } else { Err("invalid text measurement".into()) }
                }),
                LocalKind::Material | LocalKind::LineStyle | LocalKind::FillPattern => {
                    choices::entry(&local.formula, done, read).map(Val::Text)
                }
            };
            if let Ok(value) = value {
                done.insert(local.name.clone(), value);
            }
        }
        Ok(())
    }

    /// Parameter `name`'s value, and those it takes from, into `done`; `path`, the formulas being
    /// worked out, catches one that comes back to itself.
    fn resolve(
        &self,
        name: &str,
        parameters: &HashMap<&str, &Parameter>,
        set: &BTreeMap<String, Value>,
        instance: &BTreeMap<String, Value>,
        done: &mut BTreeMap<String, Val>,
        path: &mut Vec<String>,
    ) -> Result<Val, String> {
        if let Some(v) = done.get(name) {
            return Ok(v.clone());
        }
        let p = parameters.get(name).copied().ok_or_else(|| not_a_parameter(name, &self.parameters))?;
        if path.iter().any(|n| n == name) {
            return Err(format!("`{name}`'s formula comes back to itself"));
        }
        let v = match &p.formula {
            Some(_) if path.len() >= MAX_CHAIN => {
                return Err(format!("`{name}` takes from formulas taking from more than {MAX_CHAIN} others in a row: nested too deep"));
            }
            Some(f) => {
                path.push(name.to_string());
                let x = eval(f, &mut |n: &str| match self.resolve(n, parameters, set, instance, done, path)? {
                    Val::Number(x) => Ok(x),
                    Val::Text(_) => {
                        let chosen = || self.locals.iter().find(|l| l.name == n).and_then(|l| l.kind.chosen());
                        let kind = parameters.get(n).map(|q| q.kind).or_else(chosen).unwrap_or(Kind::Text);
                        Err(format!("`{n}` is {}, not a number", kind.said()))
                    }
                });
                path.pop();
                let x = x.map_err(|e| format!("parameter `{name}`: {e}"))?;
                // A whole number's formula rounds half away from zero, as Revit's does.
                Val::Number(if p.kind == Kind::Integer { x.round() } else { x })
            }
            None => {
                let local =
                    if p.instance || (!instance.is_empty() && self.allows_overrides() && !p.reporting && p.kind != Kind::ObjectVariant) {
                        instance.get(name)
                    } else {
                        None
                    };
                read(p, local.or_else(|| set.get(name)).unwrap_or(&p.value))?
            }
        };
        done.insert(name.to_string(), v.clone());
        Ok(v)
    }

    /// How IFC writes a component of it: [`Category::ifc`], with its kind's predefined type where it says one. A generic object
    /// that remembers the class it came in as writes that class, and its predefined type where IFC4 has it for the class (else
    /// none defined; nothing for a class with none); a proxy that names it, for a class IFC4 doesn't have.
    pub fn ifc(&self) -> (Cow<'static, str>, Cow<'static, str>, Option<Cow<'static, str>>) {
        if let Some(m) = self.remembered() {
            return m.product();
        }
        let (class, predefined, object) = self.category.ifc();
        let kind = self.kind.as_deref().and_then(|k| self.category.kinds().iter().find(|(n, _)| *n == k)).map(|(_, t)| *t);
        (class.into(), kind.unwrap_or(predefined).into(), object.map(Cow::Borrowed))
    }

    /// The IFC class it remembers, where it is a generic object: what its components go out as.
    pub fn remembered(&self) -> Option<&IfcClass> {
        self.ifc.as_ref().filter(|_| self.category == Category::Generic)
    }

    /// Whether it's sound: its parameters named once each, so formulas can say them, and holding
    /// what their kinds hold; its types setting only the type parameters no formula works out; its
    /// materials in the library (`has_material`); and every type building.
    pub fn check(&self, has_material: &dyn Fn(&str) -> bool) -> Result<(), String> {
        self.check_in(has_material, &mut Vec::new(), &mut 0).map(|_| ())
    }

    /// [`ObjectDefinition::check`], within a tree of nested objects: `chain` the names of the objects it is nested in, `total` the
    /// nested definitions counted so far ([`nested`]).
    /// Returns counts of nonempty pieces and marks in the first variant,
    /// before any placement-dependent adaptive geometry is added.
    pub fn check_in(
        &self,
        has_material: &dyn Fn(&str) -> bool,
        chain: &mut Vec<String>,
        total: &mut usize,
    ) -> Result<(usize, usize), String> {
        if let Some(definition) = &self.adaptive {
            definition.check()?;
        }
        if let Some(source) = &self.source {
            source.check()?;
        }
        if let Some(source) = &self.library_source {
            source.check()?;
        }
        if self.view_bindings.len() > MAX_PARAMETERS {
            return Err("view binding limit".into());
        }
        for (name, binding) in &self.view_bindings {
            if !self.parameters.iter().any(|p| {
                p.name == *name
                    && p.kind == Kind::Number
                    && !p.instance
                    && p.input.is_none()
                    && p.formula.as_deref().is_some_and(|s| binding.valid(s))
            }) {
                return Err(format!("invalid view binding for {name}"));
            }
        }
        for (what, n, most) in [
            ("parameters", self.parameters.len(), MAX_PARAMETERS),
            ("locals", self.locals.len(), MAX_LOCALS),
            ("forms", self.forms.len(), MAX_FORMS),
            // A title block draws a whole sheet's stamp: as many as an old title block held.
            ("symbols", self.symbols.len(), if self.is_title_block() { crate::titleblock::MAX_ITEMS } else { MAX_SYMBOLS }),
            ("plan points", self.plan_points.len(), MAX_LINE_POINTS),
            ("connectors", self.connectors.len(), MAX_CONNECTORS),
            ("types", self.types.len(), MAX_TYPES),
        ] {
            if n > most {
                return Err(format!("it has more than {most} {what}"));
            }
        }
        if self.types.is_empty() {
            return Err("it needs a type: add one to `types`".into());
        }
        if self.is_paper() {
            if !self.forms.is_empty() {
                let what = if self.is_title_block() { "a title block" } else { "an annotation object" };
                return Err(format!("{what} is two-dimensional: it has no forms or connectors"));
            }
            for (what, present) in [
                ("connectors", !self.connectors.is_empty()),
                ("adaptive", self.adaptive.is_some()),
                ("operation", self.operation.is_some()),
                ("work_plane_based", self.work_plane_based),
                ("default_elevation", self.default_elevation != 0.0),
            ] {
                if present {
                    return Err(format!("an annotation object is two-dimensional: it has no `{what}`"));
                }
            }
            if self.symbols.iter().any(|s| s.fill.as_ref().is_some_and(|f| f.pattern.is_some() || f.ground.is_some() || f.fixed)) {
                return Err(
                    "an annotation object's fill is drawn as its filled region `type` says: leave `pattern`, `fixed` and `ground` out"
                        .into(),
                );
            }
        } else if self.symbols.iter().any(|s| s.fill.as_ref().is_some_and(|f| f.type_name.is_some())) {
            return Err("a fill's `type` is an annotation object's: a component's fill takes a `pattern`".into());
        }
        if let Some(kind) = &self.kind {
            let kinds = self.category.kinds();
            if !kinds.iter().any(|(k, _)| k == kind) {
                let shown: String = kind.chars().take(40).collect();
                let names: Vec<&str> = kinds.iter().map(|(k, _)| *k).collect();
                return Err(if names.is_empty() {
                    format!("`kind` `{shown}`: an object of this category has no kinds; leave `kind` out")
                } else {
                    format!("`kind` is one of {}, not `{shown}`", names.join(", "))
                });
            }
        }
        if let Some(m) = &self.ifc {
            m.check()?;
        }
        self.check_planes()?;
        self.check_dimensions()?;
        self.check_pivots()?;
        // A sectional or roller door is a gate's: no window opens that way.
        if self.category == Category::Window
            && let Some(op) = self.operation.filter(|op| op.industrial())
        {
            return Err(format!("`operation` `{}` is a door's, a gate's; a window object takes another", op.name()));
        }
        if self.category.hosted() {
            for name in [WIDTH, HEIGHT] {
                if !self.parameters.iter().any(|p| p.name == name && p.kind == Kind::Length && !p.reporting) {
                    return Err(format!("a door or window object needs a length parameter `{name}`: the size of the opening it makes"));
                }
            }
            if self.parameters.iter().any(|p| p.name == WALL) {
                return Err(format!("`{WALL}` is the wall's, which a door or a window reads; name the parameter otherwise"));
            }
        }
        let material_ok = |who: &str, m: &str| {
            if m.is_empty() || has_material(m) {
                Ok(())
            } else {
                Err(format!("{who}: material `{m}` isn't in the library; add it with `material`"))
            }
        };
        let long = |f: &str| f.chars().count() > MAX_FORMULA;
        let parameters = self.parameters_by_name();
        let mut names = BTreeSet::new();
        let mut keys = BTreeSet::new();
        let mut roles = BTreeSet::new();
        for p in &self.parameters {
            if let Some(input) = &p.input {
                input.check(p)?;
                if let Some(grip) = input.grip
                    && (self.is_paper()
                        || self.adaptive.is_some()
                        || self.category.hosted()
                            && (p.name != "Width" || input.role != Some(InputRole::Width) || grip.origin != grips::Origin::Center))
                {
                    return Err(format!("unsupported plan grip for {}", p.name));
                }
                if p.reporting
                    || p.formula.is_some()
                    || !keys.insert(&input.id)
                    || (input.id != p.name && parameters.contains_key(input.id.as_str()))
                {
                    return Err(format!("conflicting or read-only input {}", input.id));
                }
                if let Some(role) = input.role
                    && !roles.insert(role)
                {
                    return Err(format!("duplicate role {role:?}"));
                }
            }
            let who = format!("parameter `{}`", p.name);
            if !nameable(&p.name) {
                return Err(format!("{who}: a name starts with a letter and holds letters, digits, `_` and spaces, up to {MAX_TEXT}"));
            }
            if !names.insert(p.name.as_str()) {
                return Err(format!("{who} is named twice"));
            }
            match (&p.formula, p.kind) {
                (Some(_), k) if k.text() => return Err(format!("{who}: {} takes no formula", k.said())),
                (Some(f), _) if long(f) => return Err(format!("{who}: its formula is longer than {MAX_FORMULA} characters")),
                _ => {}
            }
            p.check_own(&who)?;
            if let (Kind::Material, Val::Text(m)) = (p.kind, read(p, &p.value)?) {
                material_ok(&who, &m)?;
            }
        }
        // All local names, including later ones. Keep each choice kind until duplicates have been ruled out.
        let mut locals = HashMap::<&str, Vec<Kind>>::with_capacity(self.locals.len());
        for local in &self.locals {
            locals.entry(&local.name).or_default().extend(local.kind.chosen());
        }
        let chooses = |kind, name: &str| {
            parameters.get(name).is_some_and(|p| p.kind == kind) || locals.get(name).is_some_and(|kinds| kinds.contains(&kind))
        };
        let mut measures = 0;
        for local in &self.locals {
            let who = format!("local `{}`", local.name);
            if let Some(m) = &local.measure {
                measures += 1;
                if measures > MAX_TEXT_TYPES {
                    return Err(format!("{who}: too many text measurements"));
                }
                if !local.kind.is_number() || !parameters.get(m.input.as_str()).is_some_and(|p| p.kind == Kind::Text) {
                    return Err(format!("{who}: text measurement needs a text parameter and a numeric result"));
                }
                crate::text::TextType { font: m.font.clone(), ..Default::default() }.check_who(&who)?;
                for e in [&m.bold, &m.italic] {
                    if let Expr::Formula(f) = e
                        && (long(f) || self::names(f)?.iter().any(|n| !names.contains(n.as_str()) && !self.built_in(n)))
                    {
                        return Err(format!("{who}: invalid expression for measured lettering"));
                    }
                }
            }
            if !nameable(&local.name) || self.built_in(&local.name) {
                return Err(format!("{who}: a name starts with a letter and holds letters, digits, `_` and spaces, up to {MAX_TEXT}"));
            }
            if let Expr::Formula(f) = &local.formula {
                if long(f) {
                    return Err(format!("{who}: its formula is longer than {MAX_FORMULA} characters"));
                }
                if let Some(kind) = local.kind.chosen() {
                    let known = |n: &str| names.contains(n) && chooses(kind, n);
                    choices::check(&local.formula, kind, &known).map_err(|why| format!("{who}: {why}"))?;
                }
                // Every operand of a fold, even in an inactive arm, must
                // refer to an existing numeric input or an earlier number.
                let dependencies = if fold::called(f) {
                    if !local.kind.is_number() || local.measure.is_some() {
                        return Err(format!("{who}: fold requires a numeric result without a text measurement"));
                    }
                    let dependencies = fold::names(f).map_err(|why| format!("{who}: {why}"))?;
                    for n in &dependencies {
                        if !(names.contains(n.as_str()) || self.built_in(n))
                            || parameters.get(n.as_str()).is_some_and(|p| p.kind.text())
                            || locals.get(n.as_str()).is_some_and(|kinds| !kinds.is_empty())
                        {
                            return Err(format!("{who}: fold needs an earlier numeric value for `{n}`"));
                        }
                    }
                    dependencies
                } else {
                    self::names(f).unwrap_or_default()
                };
                // In order, so none comes back to itself.
                let later = |n: &String| !names.contains(n.as_str()) && locals.contains_key(n.as_str());
                if let Some(n) = dependencies.into_iter().find(later) {
                    return Err(format!("{who} reads `{n}`, which is worked out after it: put `{n}` first"));
                }
            }
            if !names.insert(local.name.as_str()) {
                return Err(format!("{who} is named twice, or as a parameter is"));
            }
        }
        for p in &self.parameters {
            if let Some(input) = &p.input {
                input.check_access(|n| names.contains(n) || self.built_in(n)).map_err(|why| format!("{}: {why}", p.name))?;
            }
        }
        // A shared parameter's GUID is one parameter: two of one object never hold it.
        let mut shared = HashMap::new();
        for p in &self.parameters {
            if let Some(q) = p.shared.and_then(|g| shared.insert(g, p)) {
                return Err(format!(
                    "parameters `{}` and `{}` are shared with one GUID; a shared parameter is one of them",
                    q.name, p.name
                ));
            }
        }
        for (t, set) in &self.types {
            let who = format!("type `{t}`");
            if t.trim().is_empty() || t.chars().count() > MAX_TEXT {
                return Err(format!("{who}: a type needs a name, up to {MAX_TEXT} characters"));
            }
            for (k, v) in set {
                let p = parameters.get(k.as_str()).copied().ok_or_else(|| format!("{who}: `{k}` isn't one of its parameters"))?;
                if p.instance {
                    return Err(format!("{who}: `{k}` is an instance parameter; each component sets its own"));
                }
                if let Some(f) = p.driven() {
                    return Err(format!(
                        "{who}: `{k}` is worked out by its formula `{f}`; change the formula, or take it away to set `{k}`"
                    ));
                }
                if p.reporting {
                    return Err(format!("{who}: `{k}` is a reporting parameter: its dimension says what it is, and nothing sets it"));
                }
                if let (Kind::Material, Val::Text(m)) = (p.kind, read(p, v)?) {
                    material_ok(&who, &m)?;
                }
            }
        }
        let trims = cutting::ToolTrims::read(&self.forms)?;
        for (i, form) in self.forms.iter().enumerate() {
            let who = format!("form {}", i + 1);
            let ways = usize::from(form.boundary().next().is_some())
                + usize::from(!form.mesh.is_empty())
                + usize::from(form.polyhedron.is_some())
                + usize::from(form.inscription.is_some());
            if ways != 1 && !(ways == 0 && form.reach.is_some()) {
                return Err(format!(
                    "{who}: it takes a `sketch` (or its `profile` or `circle`), a `mesh`, a `polyhedron` or an `inscription`, one of them"
                ));
            }
            if let Some(l) = &form.inscription {
                if form.void || form.host != PlaneRef::default() || l.size != LabelSize::Model {
                    return Err(format!("{who}: lettering needs model units in the form's own axes"));
                }
                if !l.text_type.as_ref().is_some_and(|s| self.text_types.contains_key(s)) {
                    return Err(format!("{who}: an inscription needs one of the object's text types"));
                }
            }
            form.check_cutting(&self.forms[..i], &trims).map_err(|why| format!("{who}: {why}"))?;
            if form.cuts.is_some() && !form.void {
                return Err(format!("{who}: `cuts` says what a void cuts; a solid form cuts nothing, so leave it out"));
            }
            if let Some(polyhedron) = &form.polyhedron {
                polyhedron.check(form.allow_surface).map_err(|why| format!("{who}: {why}"))?;
            }
            if form.revolves() && form.faceted() {
                return Err(format!("{who}: an axis turns a sketch, profile or circle, not a mesh or a polyhedron"));
            }
            if (form.mesh_transform.is_some() || form.mesh_lift.is_some()) && form.mesh.is_empty() {
                return Err(format!("{who}: a mesh transform requires a mesh"));
            }
            form.check_repeat().map_err(|why| format!("{who}: {why}"))?;
            form.check_transforms().map_err(|why| format!("{who}: {why}"))?;
            if let Some(map) = &form.texture_map {
                map.check(form).map_err(|why| format!("{who}: {why}"))?;
            }
            if form.sketch.len() > sketch::MAX_SKETCH {
                return Err(format!("{who}: its sketch has {} lines, more than {}", form.sketch.len(), sketch::MAX_SKETCH));
            }
            forms::check_kind(form).map_err(|e| format!("{who}: {e}"))?;
            if !form.faceted() {
                self.frame(&form.host).map_err(|e| format!("{who}: its host: {e}"))?;
            }
            if !chooses(Kind::Material, &form.material) {
                material_ok(&who, &form.material)?;
            }
            if form.bounds_array.is_some() && form.profile_bounds.is_none() {
                return Err(format!("{who}: a bounds array requires profile bounds"));
            }
            if (form.tangent_arcs || form.profile_bounds.is_some())
                && (form.kind() != forms::FormKind::Extrusion || form.circle_ref().is_some())
            {
                return Err(format!("{who}: profile bounds and tangent arcs require a sketched extrusion"));
            }
            if form.tangent_arcs && form.tangent_segments.is_some() {
                return Err(format!("{who}: choose either automatic or fixed tangent divisions"));
            }
            if form.nearest_arc_segments.is_some()
                && (form.circle_segments.is_none()
                    || form.kind() != forms::FormKind::Extrusion
                    || form.tangent_arcs
                    || form.tangent_segments.is_some()
                    || form.circle_ref().is_some())
            {
                return Err(format!("{who}: rounding arc divisions needs a sketched extrusion and an explicit circle resolution"));
            }
            if form.tangent_segments.is_some_and(|n| !(12..=256).contains(&n))
                || form.tangent_segments.is_some() && (form.kind() != forms::FormKind::Extrusion || form.circle_segments.is_some())
            {
                return Err(format!("{who}: tangent panels need an extrusion and 12 to 256 divisions per turn"));
            }
            if form.circle_segments.is_some() && !form.round() {
                return Err(format!("{who}: circle_segments requires a circle, an arc or a revolve"));
            }
            if form.lattice.is_some() && (form.kind() != forms::FormKind::Extrusion || form.void || form.faceted()) {
                return Err(format!("{who}: a lattice needs a solid extrusion"));
            }
            if form.allow_surface && (form.kind() != forms::FormKind::Extrusion || form.void) {
                return Err(format!("{who}: allow_surface requires a non-void extrusion, mesh or polyhedron"));
            }
            if form.no_volume && form.void {
                return Err(format!("{who}: no_volume is for a form that isn't a void"));
            }
            if form.tint.as_deref().is_some_and(|t| t.rgb.is_none() && (t.pen.is_none() || t.transparency.is_some())) {
                return Err(format!("{who}: a surface tint needs RGB or a pen, and transparency needs RGB"));
            }
            if form
                .tint
                .as_deref()
                .is_some_and(|t| t.material_opacity && (t.transparency.is_none() || t.pen.is_some() || form.material.is_empty()))
            {
                return Err(format!("{who}: material opacity requires a material, an RGB tint and a transparency expression"));
            }
            let mut exprs = form
                .sketch_exprs()
                .chain([&form.from, &form.to])
                .chain(&form.visible)
                .chain(form.appearance_exprs())
                .chain(form.texture_map.iter().flat_map(|m| m.exprs()));
            if exprs.any(|e| matches!(e, Expr::Formula(f) if long(f))) {
                return Err(format!("{who}: a formula of it is longer than {MAX_FORMULA} characters"));
            }
        }
        if let Some(definition) = &self.adaptive {
            for node in &definition.nodes {
                if node.is_form()
                    && !node.appearance.void
                    && parameters.get(node.appearance.material.as_str()).is_none_or(|p| p.kind != Kind::Material)
                {
                    material_ok(&node.id, &node.appearance.material)?;
                }
            }
        }
        let signs = self.symbols.iter().enumerate().filter_map(|(i, s)| Some(("symbol", i, s.text.as_ref()?)));
        let reliefs = self.forms.iter().enumerate().filter_map(|(i, f)| Some(("form", i, f.inscription.as_deref()?)));
        for (kind, i, label) in signs.chain(reliefs) {
            // A label's parts: each a parameter of the object's, its words on one line without braces.
            let styles = label.overrides.as_ref().map_or(0, |o| o.run_styles.len());
            crate::text::check_component_runs(&format!("{kind} {}", i + 1), &label.runs, label.value.chars().count(), styles)?;
            if label.overrides.is_some() && (self.is_paper() || !label.text_type.as_ref().is_some_and(|s| self.text_types.contains_key(s)))
            {
                return Err(format!("{kind} {}: text overrides need one of the component's text types", i + 1));
            }
            if !label.runs.is_empty() && (!label.parts.is_empty() || label.text_type.is_none() || self.is_paper()) {
                return Err(format!("{kind} {}: text runs need a typed component label with a value", i + 1));
            }
            if label.letter_spacing.len() > crate::text::MAX_NOTE || label.letter_spacing.iter().any(|s| !s.is_finite() || s.abs() > 1.) {
                return Err(format!("{kind} {}: letter spacing must be within one capital height", i + 1));
            }
            if label
                .text_type
                .as_ref()
                .is_some_and(|t| t.trim().is_empty() || t.chars().count() > MAX_TEXT || t.chars().any(char::is_control))
            {
                return Err(format!("{kind} {}: its text type needs a short name on one line", i + 1));
            }
            if label.parts.len() > MAX_LABEL_PARTS {
                return Err(format!("{kind} {}: its label has {} parts; a label shows up to {MAX_LABEL_PARTS}", i + 1, label.parts.len()));
            }
            for (k, p) in label.parts.iter().enumerate() {
                let said = |e: String| format!("{kind} {}: its label's part {}: {e}", i + 1, k + 1);
                if !names.contains(p.parameter.as_str()) && !self.built_in(&p.parameter) {
                    let there: Vec<&str> = self.parameters.iter().map(|q| q.name.as_str()).collect();
                    return Err(said(format!(
                        "`{}` isn't one of the object's parameters; it has {}",
                        p.parameter,
                        if there.is_empty() { "none".to_string() } else { there.join(", ") }
                    )));
                }
                part_words(p).map_err(said)?;
            }
            label.check_fields(self).map_err(|e| format!("{kind} {}: {e}", i + 1))?;
        }
        for (i, y) in self.symbols.iter().enumerate() {
            let Some(name) = &y.subcategory else { continue };
            if self.subcategory_key(name).is_none() {
                let parent = self.category.graphics_category();
                let has: Vec<&str> = crate::graphics::subcategories(parent).map(|s| s.name).collect();
                let shown: String = name.chars().take(40).collect();
                return Err(format!(
                    "symbol {}: its subcategory `{shown}` isn't one of its category's ({}); leave it out to draw it in the category",
                    i + 1,
                    if has.is_empty() { "it has none".to_string() } else { has.join(", ") }
                ));
            }
        }
        let mut ids = BTreeSet::new();
        for point in &self.plan_points {
            if let Some(id) = point.source_id
                && (id == 0 || !ids.insert(id))
            {
                return Err("a plan point ID must be positive and unique".into());
            }
            if point.at.iter().chain(&point.visible).any(|e| matches!(e, Expr::Formula(f) if long(f))) {
                return Err(format!("a formula of a plan point is longer than {MAX_FORMULA} characters"));
            }
        }
        let symbol_exprs = self.symbols.iter().flat_map(|y| {
            let label = y.text.iter().flat_map(Label::exprs);
            let dot = y.dot.iter().flat_map(|c| c.centre.iter().chain([&c.radius]));
            y.line
                .iter()
                .flatten()
                .chain(&y.visible)
                .chain(&y.pen)
                .chain(&y.order)
                .chain(y.repeat.iter().flatten())
                .chain(y.arc.iter().flat_map(|c| c.centre.iter().chain([&c.radius, &c.from, &c.to])))
                .chain(label)
                .chain(dot)
                .chain(y.fill.iter().flat_map(Fill::exprs))
        });
        if symbol_exprs.into_iter().any(|e| matches!(e, Expr::Formula(f) if long(f))) {
            return Err(format!("a formula of a symbol is longer than {MAX_FORMULA} characters"));
        }
        for (i, y) in self.symbols.iter().enumerate() {
            if let Some(v) = y.visibility {
                v.check_symbol().map_err(|e| format!("symbol {}: {e}", i + 1))?;
            }
            if y.repeat.len() > if self.is_paper() { 0 } else { Symbol::AXES } {
                return Err(format!(
                    "symbol {}: a component's symbol repeats on up to {} axes, an annotation's on none",
                    i + 1,
                    Symbol::AXES
                ));
            }
            if y.order.is_some() && self.is_paper() {
                return Err(format!("symbol {}: `order` is for a component's symbol", i + 1));
            }
            if y.pen.is_some() && self.is_paper() {
                return Err(format!(
                    "symbol {}: `pen` is for a component's symbol; an annotation's takes a line style, a filled region type or a text type",
                    i + 1
                ));
            }
            let pattern = y.fill.as_ref().is_some_and(|f| f.pattern.is_some() || f.ground.is_some());
            if y.mask && (self.is_paper() || y.dot.is_none() && y.fill.is_none() || y.color.is_some() || pattern) {
                return Err(format!(
                    "symbol {}: `mask` is for a component's `dot` or `fill` with no colour, no pattern and no ground (an annotation's fill has the type Masking)",
                    i + 1
                ));
            }
            if let Some(p) = y.fill.as_ref().and_then(|f| f.pattern.as_ref())
                && (p.trim().is_empty() || p.chars().count() > crate::graphics::MAX_NAME)
            {
                return Err(format!(
                    "symbol {}: its fill's `pattern` names a fill pattern in 1 to {} characters; leave it out to fill it solid",
                    i + 1,
                    crate::graphics::MAX_NAME
                ));
            }
        }
        annotation::check_text_types(self)?;
        self.check_styles()?;
        if self.is_paper() {
            annotation::check(self)?;
        }
        self.check_title_block()?;
        self.check_options()?;
        self.check_connectors()?;
        self.check_nested(has_material, chain, total)?;
        // Each formula read once across the types; past what an object may build, refused.
        let (mut read, mut built, mut cuts) = (HashMap::new(), 0, csg::Meter::default());
        let mut solving = constraints::Meter::default();
        let mut meter = nested::Meter::default();
        let mut first = (0, 0);
        for (index, t) in self.types.keys().enumerate() {
            let pieces = self
                .values_indexed(t, &BTreeMap::new(), DEFAULT_WALL, &BTreeMap::new(), &parameters, (&mut read, None))
                .and_then(|v| {
                    let marks = self.marks_metered(&v, None, &mut meter)?.len();
                    self.snap_points(&v)?;
                    if index == 0 {
                        first.1 = marks;
                    }
                    self.check_dimensions_for(&v)?;
                    self.check_pivot_values(&v)?;
                    // Its dimensions solved for the type: what they hold built where they put it.
                    let mut pieces = match self.flexed_with(&v, &mut solving).map_err(|e| e.to_string())? {
                        Cow::Borrowed(_) => {
                            let mut p = self.build(&MeshKernel, &v, &mut read, &mut cuts)?;
                            p.extend(self.nested_pieces(&v, &mut meter)?);
                            p
                        }
                        Cow::Owned(f) => {
                            let mut p = f.build(&MeshKernel, &v, &mut HashMap::new(), &mut cuts)?;
                            p.extend(f.nested_pieces(&v, &mut meter)?);
                            p
                        }
                    };
                    pieces.shrink_to_fit();
                    Ok(pieces)
                })
                .map_err(|e| format!("type `{t}`: {e}"))?;
            if index == 0 {
                first.0 = pieces.iter().filter(|p| !p.tris.is_empty()).count();
            }
            built += pieces.iter().map(|p| p.tris.len()).sum::<usize>();
            if built > MAX_BUILT {
                return Err(format!("its types build more than {MAX_BUILT} triangles together"));
            }
        }
        Ok(first)
    }

    /// Whether its connectors are sound: at most one `power`; each kind with its system, its poles and its numbers
    /// in range, for every type.
    fn check_connectors(&self) -> Result<(), String> {
        if self.connectors.iter().filter(|c| c.kind == ConnectorKind::Power).count() > 1 {
            return Err("it has two power connectors: keep one, a device draws its load through one".into());
        }
        let long = |e: &Expr| matches!(e, Expr::Formula(f) if f.chars().count() > MAX_FORMULA);
        for (i, c) in self.connectors.iter().enumerate() {
            let who = format!("connector {}", i + 1);
            if c.classification.chars().count() > MAX_TEXT || c.name.chars().count() > MAX_TEXT {
                return Err(format!("{who}: its name or classification is longer than {MAX_TEXT} characters"));
            }
            let placed = c.at.iter().flatten().chain(c.direction.iter().flatten()).chain(c.size.iter());
            if placed.into_iter().any(long) {
                return Err(format!("{who}: a formula of it is longer than {MAX_FORMULA} characters"));
            }
            if c.kind != ConnectorKind::Pipe && c.domain.is_some() {
                return Err(format!("{who}: a `domain` is a pipe connector's: cold, hot, waste, vent, storm or gas"));
            }
            if c.kind.electrical() {
                if c.flow != Flow::Both {
                    return Err(format!("{who}: a `flow` is a pipe's, data's or earthing's connector's, not an electrical device's"));
                }
                if c.size.is_some() {
                    return Err(format!("{who}: a `size` is a pipe's, data's or earthing's connector's, not an electrical device's"));
                }
            } else {
                if c.system.is_some() {
                    return Err(format!("{who}: a `system` is a power or a switch connector's, not a {:?} one's", c.kind).to_lowercase());
                }
                if c.at.is_none() {
                    return Err(format!("{who}: a pipe, data or earthing connector needs `at`, where it is in the object's axes"));
                }
                if !matches!(&c.load_va, Load::One(Expr::Number(x)) if *x == 0.0) {
                    return Err(format!("{who}: only a power connector carries a load; leave `load_va` out"));
                }
            }
            if c.kind == ConnectorKind::Pipe {
                // A fitting's or a valve's takes the domain of the pipe it joins, as its system is the pipe's.
                if c.domain.is_none() && !matches!(self.category, Category::PipeFitting | Category::PipeAccessory) {
                    return Err(format!(
                        "{who}: a pipe connector needs its `domain`: cold, hot, waste, vent, storm or gas (only a pipe fitting's or accessory's takes its pipe's)"
                    ));
                }
                if c.direction.is_none() || c.size.is_none() {
                    return Err(format!(
                        "{who}: a pipe connector needs its `direction` (the way the pipe leaves it) and its `size` (DN, mm)"
                    ));
                }
            }
            let loads: &[Expr] = match &c.load_va {
                Load::One(e) => std::slice::from_ref(e),
                Load::PerPhase(v) => v,
            };
            if [&c.voltage, &c.power_factor].into_iter().chain(loads).any(long) {
                return Err(format!("{who}: a formula of it is longer than {MAX_FORMULA} characters"));
            }
            match (c.kind, c.system) {
                (ConnectorKind::Power, Some(ConnectorSystem::PowerBalanced | ConnectorSystem::PowerUnbalanced))
                | (ConnectorKind::Switch, Some(ConnectorSystem::Switch)) => {}
                (ConnectorKind::Power, _) => {
                    return Err(format!("{who}: a power connector's system is `power-balanced` or `power-unbalanced`"));
                }
                (ConnectorKind::Switch, _) => {
                    return Err(format!("{who}: a switch connector's system is `switch`"));
                }
                _ => {}
            }
            if !(1..=3).contains(&c.poles) {
                return Err(format!("{who}: poles are 1, 2 or 3, not {}", c.poles));
            }
            if let Load::PerPhase(v) = &c.load_va
                && (c.system != Some(ConnectorSystem::PowerUnbalanced) || v.len() != usize::from(c.poles))
            {
                return Err(format!(
                    "{who}: a load per phase is a list of one for each pole ({}) on a `power-unbalanced` connector; a balanced one takes a single load",
                    c.poles
                ));
            }
        }
        for t in self.types.keys() {
            self.connector_values(t, &BTreeMap::new()).map_err(|e| format!("type `{t}`: {e}"))?;
        }
        Ok(())
    }

    /// Its connectors, worked out for type `type_name` and a component's `instance` values.
    pub fn connector_values(&self, type_name: &str, instance: &BTreeMap<String, Value>) -> Result<Vec<ConnectorValues>, String> {
        if self.connectors.is_empty() {
            return Ok(Vec::new());
        }
        let values = self.values(type_name, instance)?;
        let mut read = HashMap::new();
        let mut out = Vec::new();
        for (i, c) in self.connectors.iter().enumerate() {
            let who = format!("connector {}", i + 1);
            let said = |what: &str, e: String| format!("{who}: its {what}: {e}");
            let voltage = number(&c.voltage, &values, &mut read).map_err(|e| said("voltage", e))?;
            let power_factor = number(&c.power_factor, &values, &mut read).map_err(|e| said("power factor", e))?;
            let by_phase = match &c.load_va {
                Load::One(e) => {
                    let all = number(e, &values, &mut read).map_err(|e| said("load", e))?;
                    if c.kind == ConnectorKind::Switch {
                        if all != 0.0 {
                            return Err(format!("{who}: a switch carries no load; leave `load_va` out"));
                        }
                        Vec::new()
                    } else {
                        vec![all / f64::from(c.poles.max(1)); usize::from(c.poles)]
                    }
                }
                Load::PerPhase(v) => {
                    v.iter().map(|e| number(e, &values, &mut read).map_err(|e| said("load", e))).collect::<Result<_, _>>()?
                }
            };
            if c.kind == ConnectorKind::Power {
                if voltage <= 0.0 || voltage > MAX_VOLTAGE {
                    return Err(format!("{who}: its voltage is {voltage} V; it takes more than 0 and up to {MAX_VOLTAGE}"));
                }
                if power_factor <= 0.0 || power_factor > 1.0 {
                    return Err(format!("{who}: its power factor is {power_factor}; it takes more than 0 and up to 1"));
                }
                if let Some(x) = by_phase.iter().find(|x| !(0.0..=MAX_LOAD_VA).contains(*x)) {
                    return Err(format!("{who}: its load is {x} VA; it takes 0 up to {MAX_LOAD_VA}"));
                }
            }
            let at = match &c.at {
                None => None,
                Some(v) => Some(point(v, &values, &mut read).map_err(|e| said("place", e))?),
            };
            let direction = match &c.direction {
                None => None,
                Some(v) => {
                    let d = point(v, &values, &mut read).map_err(|e| said("direction", e))?;
                    let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
                    if len < 1e-9 {
                        return Err(format!("{who}: its direction has no length: give the way it faces"));
                    }
                    Some(d.map(|x| x / len))
                }
            };
            let size = match &c.size {
                None => None,
                Some(e) => {
                    let x = number(e, &values, &mut read).map_err(|e| said("size", e))?;
                    if x <= 0.0 || x > MAX_CONNECTOR_SIZE {
                        return Err(format!("{who}: its size is {x} mm; it takes more than 0 and up to {MAX_CONNECTOR_SIZE}"));
                    }
                    Some(x)
                }
            };
            out.push(ConnectorValues {
                id: c.id,
                guid: c.guid,
                name: c.name.clone(),
                kind: c.kind,
                system: c.system,
                domain: c.domain,
                flow: c.flow,
                at,
                direction,
                size,
                poles: c.poles,
                voltage,
                load_va: by_phase.iter().sum(),
                load_va_by_phase: by_phase,
                power_factor,
                classification: c.classification.clone(),
            });
        }
        Ok(out)
    }

    /// Its visible forms' solids, sized by `values`, less what its voids cut.
    pub fn pieces(&self, values: &BTreeMap<String, Val>) -> Result<Vec<Piece>, String> {
        self.pieces_at(values, None)
    }

    pub fn pieces_at(&self, values: &BTreeMap<String, Val>, placement: Option<&crate::adaptive::Placement>) -> Result<Vec<Piece>, String> {
        self.pieces_metered(values, placement, &mut nested::Meter::default())
    }

    /// [`ObjectDefinition::pieces_at`], its nested instances' builds counted by `meter`, shared by the whole tree.
    pub(crate) fn pieces_metered(
        &self,
        values: &BTreeMap<String, Val>,
        placement: Option<&crate::adaptive::Placement>,
        meter: &mut nested::Meter,
    ) -> Result<Vec<Piece>, String> {
        let flexed = self.flexed(values).map_err(|e| e.to_string())?;
        let mut pieces = flexed.build(&MeshKernel, values, &mut HashMap::new(), &mut csg::Meter::default())?;
        pieces.extend(flexed.nested_pieces(values, meter)?);
        if let Some(definition) = &self.adaptive {
            pieces.extend(definition.evaluate(values, placement.unwrap_or(&definition.preview)).pieces());
        }
        Ok(pieces)
    }

    /// The marks of its visible symbols, sized by `values`, in its own axes: an arc as a polyline of short chords, a label
    /// a label as its anchor (lettered by [`lettering`] where it is placed), a dot as it is.
    pub fn marks(&self, values: &BTreeMap<String, Val>) -> Result<Vec<Mark>, String> {
        Ok(self.marks_tagged(values)?.into_iter().map(|(m, ..)| m).collect())
    }

    /// The subcategory key (`dooropening`) a symbol naming `name` is drawn in: the one of its category's subcategories that
    /// is called so, in any case; none for a name its category has none of.
    pub fn subcategory_key(&self, name: &str) -> Option<&'static str> {
        let parent = self.category.graphics_category();
        crate::graphics::subcategories(parent).find(|s| s.name.eq_ignore_ascii_case(name.trim())).map(|s| s.key)
    }

    /// [`ObjectDefinition::marks`], each with the subcategory key it is drawn in (none, its category).
    pub fn marks_tagged(&self, values: &BTreeMap<String, Val>) -> Result<Vec<Tagged>, String> {
        self.marks_metered(values, None, &mut nested::Meter::default())
    }

    /// [`ObjectDefinition::marks_tagged`] that a view at detail level `detail` draws: each symbol's Visibility Settings, a nested
    /// instance's over its object's symbols, and with none Medium and Fine ([`visibility::SYMBOL_DEFAULT`]).
    pub fn marks_in(&self, values: &BTreeMap<String, Val>, detail: crate::graphics::Detail) -> Result<Vec<Tagged>, String> {
        self.marks_metered(values, Some(detail), &mut nested::Meter::default())
    }

    /// [`ObjectDefinition::marks_tagged`], at `detail` if it says (else every symbol), its nested instances' counted by `meter`.
    pub(crate) fn marks_metered(
        &self,
        values: &BTreeMap<String, Val>,
        detail: Option<crate::graphics::Detail>,
        meter: &mut nested::Meter,
    ) -> Result<Vec<Tagged>, String> {
        let mut out = self.own_marks(values, detail, |_, mark| mark)?;
        out.extend(self.nested_marks(values, detail, meter)?);
        Ok(out)
    }

    /// Points in the same local coordinates as plan marks, in declaration order.
    pub fn snap_points(&self, values: &BTreeMap<String, Val>) -> Result<Vec<PlanSnap>, String> {
        let mut read = HashMap::new();
        let mut points = Vec::new();
        for (i, point) in self.plan_points.iter().enumerate() {
            let [x, y] = &point.at;
            let mut n = |e| number(e, values, &mut read).map_err(|why| format!("plan point {}: {why}", i + 1));
            // Validate coordinates even for inactive points.
            let at = P2(n(x)?, n(y)?);
            if point.visible.as_ref().map(n).transpose()? != Some(0.) {
                points.push(PlanSnap { at, source_id: point.source_id });
            }
        }
        Ok(points)
    }

    /// The object's own plan marks with their source indices for picking. Every copy selects its original symbol.
    pub fn symbols_indexed(&self, values: &BTreeMap<String, Val>, detail: crate::graphics::Detail) -> Result<Vec<(usize, Tagged)>, String> {
        self.own_marks(values, Some(detail), |i, mark| (i, mark))
    }

    fn own_marks<T>(
        &self,
        values: &BTreeMap<String, Val>,
        detail: Option<crate::graphics::Detail>,
        mut tagged: impl FnMut(usize, Tagged) -> T,
    ) -> Result<Vec<T>, String> {
        let mut read = HashMap::new();
        let (mut out, mut left) = (Vec::new(), array::MAX_POINTS);
        for (i, sym) in self.symbols.iter().enumerate() {
            let Some((seed, sub, ink)) = self.symbol_read(i, values, detail, &mut read)? else { continue };
            let mut copies =
                sym.copies(&seed, &mut left, |e| number(e, values, &mut read)).map_err(|e| format!("symbol {}: {e}", i + 1))?;
            if let Some(l) = sym.text.as_ref().filter(|l| l.overrides.as_ref().is_some_and(|o| !o.series.is_empty())) {
                for (offset, copy) in copies.iter_mut().enumerate() {
                    if let Mark::Label { text, layout, .. } = copy {
                        (*text, layout.runs, layout.pens) = l
                            .content(self, values, offset + 1, |e| number(e, values, &mut read))
                            .map_err(|e| format!("symbol {}: {e}", i + 1))?;
                    }
                }
            }
            out.push(tagged(i, (seed, sub, ink.clone())));
            out.extend(copies.into_iter().map(|mark| tagged(i, (mark, sub, ink.clone()))));
        }
        Ok(out)
    }

    /// Symbol `i` as a plan at `detail` (else at any) draws it, sized by `values`, in the object's axes: what a front end
    /// outlines it by where it is selected or boxed, the first of an array's. None where its Visible or its Visibility Settings leave it out, or where
    /// it has no place in the list.
    pub fn symbol_mark(
        &self,
        i: usize,
        values: &BTreeMap<String, Val>,
        detail: Option<crate::graphics::Detail>,
    ) -> Result<Option<Mark>, String> {
        Ok(self.symbol_read(i, values, detail, &mut HashMap::new())?.map(|(mark, ..)| mark))
    }

    fn evaluated_label<'a>(
        &self,
        l: &'a Label,
        values: &BTreeMap<String, Val>,
        mut n: impl FnMut(&'a Expr) -> Result<f64, String>,
    ) -> Result<Option<Mark>, String> {
        let (at, height) = (P2(n(&l.at[0])?, n(&l.at[1])?), n(&l.height)?);
        if height <= 0.0 {
            return Err(format!("its text has height {height}; it needs a height above zero"));
        }
        let (text, runs, pens) = l.content(self, values, 0, &mut n)?;
        if text.trim().is_empty() && l.overrides.as_ref().is_some_and(|o| o.hide_empty || !o.choices.is_empty()) {
            return Ok(None);
        }
        let wrap = l
            .wrap
            .as_ref()
            .map(&mut n)
            .transpose()?
            .filter(|&w| w != 0. || !matches!(&l.wrap, Some(Expr::Formula(_))) || self.is_paper() || l.text_type.is_none());
        if wrap.is_some_and(|w| w <= 0.) {
            return Err("its text wrap needs a width above zero".into());
        }
        let (mut align, mut valign) = (l.align, l.valign);
        let mut own = l.text_type.as_ref().and_then(|name| self.text_types.get(name)).cloned();

        if let Some(o) = &l.overrides {
            let t = own.as_mut().ok_or("its text overrides need an object text type")?;
            let cols = [Align::Left, Align::Center, Align::Right];
            if let Some(e) = &o.anchor {
                let a = n(e)?.round();
                if !(1.0..=9.0).contains(&a) {
                    return Err("its text anchor must be between 1 and 9".into());
                }
                let a = a as usize - 1;
                align = cols[a % 3];
                valign = [VAlign::Top, VAlign::Middle, VAlign::Bottom][a / 3];
            }
            for (value, field) in [(&o.bold, &mut t.bold), (&o.italic, &mut t.italic), (&o.underline, &mut t.underline)] {
                if let Some(e) = value {
                    *field = n(e)? != 0.;
                }
            }
            for (value, field) in
                [(&o.tracking, &mut t.tracking), (&o.width_factor, &mut t.width_factor), (&o.line_spacing, &mut t.line_spacing)]
            {
                if let Some(e) = value {
                    *field = n(e)?;
                }
            }
            t.check_who("symbol text")?;
        }
        let layout = Box::new(LabelLayout {
            name: l.text_type.clone(),
            own,
            size: l.size,
            paragraphs: l.overrides.iter().flat_map(|o| &o.paragraphs).map(|p| p.evaluated(&mut n)).collect::<Result<_, _>>()?,
            runs,
            pens,
            angle: l.angle.as_ref().map(&mut n).transpose()?,
            valign,
            wrap,
            spacing: l.letter_spacing.clone(),
        });
        Ok(Some(Mark::Label { at, height, text, align, layout }))
    }

    /// [`ObjectDefinition::symbol_mark`] with its subcategory, `read` holding the formulas read already.
    fn symbol_read<'a>(
        &'a self,
        i: usize,
        values: &BTreeMap<String, Val>,
        detail: Option<crate::graphics::Detail>,
        read: &mut HashMap<&'a str, Result<Node, String>>,
    ) -> Result<Option<Tagged>, String> {
        let Some(sym) = self.symbols.get(i) else { return Ok(None) };
        let said = |e: String| format!("symbol {}: {e}", i + 1);
        let ways = usize::from(!sym.line.is_empty())
            + usize::from(sym.arc.is_some())
            + usize::from(sym.text.is_some())
            + usize::from(sym.dot.is_some())
            + usize::from(sym.fill.is_some());
        if ways != 1 || sym.line.len() > MAX_LINE_POINTS {
            return Err(said(format!(
                "it takes a `line` of up to {MAX_LINE_POINTS} points, an `arc`, a `text`, a `dot` or a `fill`, one of them"
            )));
        }
        // An annotation object's fill is `annotation::marks`' to draw, as its filled region type says.
        if sym.fill.is_some() && self.is_paper() {
            return Ok(None);
        }
        if let Some(f) = &sym.fill {
            let points = f.rings.iter().map(Vec::len).sum::<usize>() + f.circles.len() * DISC_SIDES;
            if points > MAX_SYMBOL_POINTS {
                return Err(said(format!("its fill takes at most {MAX_SYMBOL_POINTS} points")));
            }
            let limit = max_fill_loops(points);
            if !(1..=limit).contains(&(f.rings.len() + f.circles.len())) || f.rings.iter().any(|l| l.len() < 3 || l.len() > MAX_LOOP_POINTS)
            {
                return Err(said(format!(
                    "its fill takes 1 to {limit} rings, each of 3 to {MAX_LOOP_POINTS} points, not {} rings of {} points",
                    f.rings.len() + f.circles.len(),
                    f.rings.iter().map(|l| l.len().to_string()).collect::<Vec<_>>().join(", ")
                )));
            }
        }
        if let Some(v) = &sym.visible
            && number(v, values, read).map_err(said)? == 0.0
        {
            return Ok(None);
        }
        if let Some(d) = detail
            && !sym.visibility.unwrap_or(visibility::SYMBOL_DEFAULT).at(d)
        {
            return Ok(None);
        }
        let sub = sym.subcategory.as_deref().and_then(|n| self.subcategory_key(n));
        let mut n = |e: &'a Expr| number(e, values, read).map_err(said);
        let pen = sym.pen.as_ref().map(&mut n).transpose()?.map(f64::round).filter(|pen| (1.0..=255.0).contains(pen));
        let style = sym.style.as_ref().and_then(|name| self.drawn_in(Kind::LineStyle, name, values)).map(Arc::from);
        let order = match sym.order.as_ref().map(&mut n).transpose()? {
            None | Some(0.) => None,
            Some(v) if v > 0. && v <= 50. => Some((v / 10.).round().max(1.) as u8 * 10),
            Some(v) => return Err(said(format!("display priority {v} is outside 0 to 50"))),
        };
        let ink = Ink { color: sym.color, pen: pen.map(|pen| pen as u8), style, order };
        if let Some(c) = &sym.dot {
            let (centre, r) = (P2(n(&c.centre[0])?, n(&c.centre[1])?), n(&c.radius)?);
            if r <= 0.0 {
                return Err(said(format!("its dot has radius {r}; it needs a radius above zero")));
            }
            if sym.mask {
                return Ok(Some((Mark::Mask(vec![disc(centre, r)]), sub, ink)));
            }
            return Ok(Some((Mark::Dot { centre, radius: r }, sub, ink)));
        }
        if let Some(f) = &sym.fill {
            let mut rings = Vec::with_capacity(f.rings.len());
            for l in &f.rings {
                let mut ring = Vec::with_capacity(l.len());
                for [a, b] in l {
                    ring.push(P2(n(a)?, n(b)?));
                }
                rings.push(ring);
            }
            rings.extend(f.round(&mut n)?);
            // Where a mask encloses nothing for these values there is nothing to hide.
            if sym.mask {
                return Ok(Some((Mark::Mask(rings), sub, ink)));
            }
            let ground = match f.ground.as_ref().map(&mut n).transpose()?.map(f64::round) {
                Some(-1.0) => Some(Ground::Paper),
                Some(pen) if (1.0..=255.0).contains(&pen) => Some(Ground::Pen(pen as u8)),
                _ => None,
            };
            // Nested as a drafting filled region's sketch is: a ring that crosses another, or one that encloses nothing, is refused.
            if f.ground.is_none()
                && let Err(problems) = fill_profile(&rings)
            {
                let name = |k: usize| format!("its fill's edge {}", k + 1);
                return Err(said(crate::sketch::say(&problems, &name)));
            }
            let pattern = f.pattern.as_ref().and_then(|name| self.drawn_in(Kind::FillPattern, name, values)).map(str::to_owned);
            let mark = Mark::Fill { rings, pattern, origin: P2(0.0, 0.0), x: P2(1.0, 0.0), fixed: f.fixed, ground };
            return Ok(Some((mark, sub, ink)));
        }
        if let Some(l) = &sym.text {
            let mark = self.evaluated_label(l, values, |e| number(e, values, read)).map_err(said)?;
            return Ok(mark.map(|mark| (mark, sub, ink)));
        }
        let mut pts = Vec::new();
        for [a, b] in &sym.line {
            pts.push(P2(n(a)?, n(b)?));
        }
        if let Some(c) = &sym.arc {
            let (centre, r, from, to) = (P2(n(&c.centre[0])?, n(&c.centre[1])?), n(&c.radius)?, n(&c.from)?, n(&c.to)?);
            if r <= 0.0 || (to - from).abs() > 360.0 || to == from {
                return Err(said(format!(
                    "its arc has radius {r} and runs from {from} to {to} degrees; it needs a radius above zero and up to a full turn"
                )));
            }
            let steps = ((to - from).abs() / ARC_STEP).ceil().max(1.0) as usize;
            pts.extend((0..=steps).map(|k| {
                let (s, c) = (from + (to - from) * k as f64 / steps as f64).to_radians().sin_cos();
                P2(centre.0 + r * c, centre.1 + r * s)
            }));
        }
        Ok(Some((Mark::Line(pts), sub, ink)))
    }

    /// Its visible forms' solids, sized by `values`, less what its voids cut; `read`, its formulas as
    /// read already, and `cuts`, what the cutting may still cost.
    pub fn build<'a>(
        &'a self,
        kernel: &impl FormKernel,
        values: &BTreeMap<String, Val>,
        read: &mut HashMap<&'a str, Result<Node, String>>,
        cuts: &mut csg::Meter,
    ) -> Result<Vec<Piece>, String> {
        // Each solid with the form it is of, and each void with how many solids precede it.
        let (mut solids, mut of, mut voids) = (Vec::new(), Vec::new(), Vec::new());
        let mut arrays = array::Budget::default();
        let mut finite = BTreeMap::new();
        let trims = cutting::ToolTrims::read(&self.forms)?;
        for (i, form) in self.forms.iter().enumerate() {
            if trims.trimmers.contains(&i) {
                continue;
            }
            if form.void && (!form.repeat.is_empty() || form.radial.is_some()) {
                form.check_repeat().map_err(|why| format!("form {}: {why}", i + 1))?;
            }
            if form.void && form.reach.is_some() {
                voids.push((i, solids.len(), None, Vec::new()));
                continue;
            }
            let Some(mut solid) = kernel.form(self, form, values, read).map_err(|e| format!("form {}: {e}", i + 1))? else {
                continue;
            };
            if !form.void {
                let seed = solids.len();
                solids.push(solid);
                for d in form.offsets(|e| number(e, values, read)).map_err(|e| format!("form {}: {e}", i + 1))? {
                    let copy = kernel.copy(&solids[seed], d, &mut arrays).map_err(|e| format!("form {}: {e}", i + 1))?;
                    solids.push(copy);
                }
                for frame in form.turns(|e| number(e, values, read)).map_err(|e| format!("form {}: {e}", i + 1))? {
                    let copy = kernel.turn(&solids[seed], frame, &mut arrays).map_err(|e| format!("form {}: {e}", i + 1))?;
                    solids.push(copy);
                }
                of.resize(solids.len(), form);
            } else if form.cuts().forms() {
                if let Some(indices) = trims.tools.get(&i) {
                    for &j in indices {
                        let trim = &self.forms[j];
                        let why = |e| format!("form {} trimming cutter {}: {e}", j + 1, i + 1);
                        // Half-spaces depend on the target's bounds. A finite
                        // trimmer has the same shape for every target.
                        if let Some(reach) = trim.reach {
                            if let Some(mut half) = kernel.endless(self, trim, reach, &[&mut solid], values, read).map_err(why)? {
                                kernel.cut(&mut solid, &mut half, cuts).map_err(why)?;
                            }
                        } else {
                            let tool = match finite.entry(j) {
                                std::collections::btree_map::Entry::Occupied(entry) => entry.into_mut(),
                                std::collections::btree_map::Entry::Vacant(entry) => {
                                    let shape = kernel.form(self, trim, values, read).map_err(why)?;
                                    entry.insert(shape.map(|s| kernel.cutter(s, trim.inside)))
                                }
                            };
                            if let Some(tool) = tool {
                                kernel.cut(&mut solid, tool, cuts).map_err(why)?;
                            }
                        }
                    }
                }
                // All copies use the same preceding solids and group filter.
                // Keep the copies separate so overlapping cuts remove their
                // union, without treating intersecting shells as one mesh.
                let mut copies = Vec::new();
                if !form.repeat.is_empty() {
                    let why = |e| format!("form {}: {e}", i + 1);
                    for offset in form.offsets(|e| number(e, values, read)).map_err(why)? {
                        let copy = kernel.copy(&solid, offset, &mut arrays).map_err(why)?;
                        copies.push(kernel.cutter(copy, false));
                    }
                }
                voids.push((i, solids.len(), Some(kernel.cutter(solid, form.inside)), copies));
            }
        }
        // Each void cuts only the solids that precede it. A host-only void never enters this list.
        for (i, before, cutter, mut copies) in voids {
            let form = &self.forms[i];
            let mut found: Vec<_> = solids[..before].iter_mut().zip(&of).filter(|(_, solid)| form.takes(solid)).map(|(s, _)| s).collect();
            let cutter = match (cutter, form.reach) {
                (None, Some(reach)) => {
                    kernel.endless(self, form, reach, &found, values, read).map_err(|e| format!("form {}: {e}", i + 1))?
                }
                (cutter, _) => cutter,
            };
            let Some(mut cutter) = cutter else { continue };
            for blade in std::iter::once(&mut cutter).chain(&mut copies) {
                for solid in &mut found {
                    kernel.cut(solid, blade, cuts).map_err(|e| format!("form {}: {e}", i + 1))?;
                }
            }
        }
        Ok(solids.into_iter().map(Into::into).filter(|p: &Piece| !p.tris.is_empty()).collect())
    }

    /// Form `i`'s own solid, sized by `values`, before any void cuts it: `None` where its `visible`
    /// says it isn't there. `read`, its formulas as read already.
    pub fn solid<'a>(
        &'a self,
        i: usize,
        values: &BTreeMap<String, Val>,
        read: &mut HashMap<&'a str, Result<Node, String>>,
    ) -> Result<Option<Piece>, String> {
        let form = &self.forms[i];
        if let Some(reach) = form.reach {
            return self.endless_piece(i, reach, values, read);
        }
        let Some(piece) = self.mesh_form(form, values, read)? else { return Ok(None) };
        let offsets = form.offsets(|e| number(e, values, read))?;
        let turns = form.turns(|e| number(e, values, read))?;
        piece.selection(offsets, turns).map(Some)
    }

    pub fn mesh_form<'a>(
        &'a self,
        form: &'a Form,
        values: &BTreeMap<String, Val>,
        read: &mut HashMap<&'a str, Result<Node, String>>,
    ) -> Result<Option<Piece>, String> {
        let mut num = |e: &'a Expr| number(e, values, read);
        if let Some(v) = &form.visible
            && num(v)? == 0.0
        {
            return Ok(None);
        }
        let shadow = form.shadow.as_deref().map(|settings| settings.evaluated(&mut num)).transpose()?.unwrap_or_default();
        let material = match values.get(&form.material) {
            Some(Val::Text(m)) => m.clone(),
            // A choice that these inputs don't come to.
            _ if self.names_material(&form.material) => String::new(),
            _ => form.material.clone(),
        };
        let tint = if let Some(t) = form.tint.as_deref().filter(|t| material.is_empty() || t.material_opacity) {
            t.evaluated(&mut num)?
        } else {
            None
        };
        let mut placement = form.placement(&mut num)?;
        let mut piece = if !form.mesh.is_empty() {
            mesh(&form.mesh, material, MeshPlacement::read(form, &mut num)?, form.allow_surface)?
        } else if let Some(l) = form.inscription.as_deref() {
            let Some(mark) = self.evaluated_label(l, values, &mut num)? else { return Ok(None) };
            let (from, to) = (num(&form.from)?, num(&form.to)?);
            if from == to && !form.allow_surface {
                return Err("a flat inscription needs allow_surface".into());
            }
            let tris = inscription::triangles(self, &mark, from, to)?;
            if tris.is_empty() {
                return Ok(None);
            }
            surfaced(tris, material, from == to)?
        } else if let Some(polyhedron) = &form.polyhedron {
            let corners = polyhedron.corners(&mut num)?;
            let mut samples = texture::Samples::read(form, &mut num)?;
            let tris = polyhedron.triangles(&corners, form.allow_surface, samples.as_mut())?;
            if tris.is_empty() {
                return Ok(None);
            }
            let mut piece = surfaced(tris, material, form.allow_surface)?;
            if let Some(samples) = samples {
                let reversed = placement.as_ref().is_some_and(|axes| !axes.right_handed());
                piece.texture_map = Some(samples.finish(reversed));
            }
            piece
        } else if form.kind() != forms::FormKind::Extrusion && form.kind() != forms::FormKind::Revolve {
            let frame = self.frame(&form.host).map_err(|e| format!("its host: {e}"))?;
            let (tris, plan) = forms::build(form, &frame, &mut num)?.unwrap_or_default();
            let (bottom, top) = heights(&tris);
            // Seen from above: a sweep on a level plane, the band it covers; else the hull of what it builds.
            let (outline, holes) =
                plan.unwrap_or_else(|| (crate::geom::hull(tris.iter().flatten().map(|p| P2(p[0], p[1])).collect()), Vec::new()));
            Piece {
                caps: tris.len(),
                tris,
                outline,
                holes,
                bottom,
                top,
                material,
                round: false,
                surface: form.open_sweep(),
                no_volume: false,
                shadow: Default::default(),
                tint: None,
                texture_map: None,
                vis: None,
                layer: None,
            }
        } else {
            let (regions, lattice_cap) = form.profile_with_cap(&mut num)?;
            let (from, to) = (num(&form.from)?, num(&form.to)?);
            let surface = form.allow_surface && !form.void && !form.revolves() && to == from;
            if to < from || (to == from && !surface) {
                let unit = if form.revolves() { " degrees" } else { "" };
                return Err(format!("sweeps nothing: from {from} to {to}{unit}"));
            }
            let frame = self.frame(&form.host).map_err(|e| format!("its host: {e}"))?;
            match form.axis_ends() {
                Some([p, q]) => {
                    if to - from > 360.0 {
                        return Err(format!("turns more than all the way round: from {from} to {to} degrees, 360 at most"));
                    }
                    let axis = [P2(num(&p[0])?, num(&p[1])?), P2(num(&q[0])?, num(&q[1])?)];
                    let (tris, outline) = revolve(&regions, axis, (from, to), form.sides(&mut num)?, &frame)?;
                    let (bottom, top) = heights(&tris);
                    Piece {
                        caps: tris.len(),
                        tris,
                        outline,
                        holes: Vec::new(),
                        bottom,
                        top,
                        material,
                        round: false,
                        surface: false,
                        no_volume: false,
                        shadow: Default::default(),
                        tint: None,
                        texture_map: None,
                        vis: None,
                        layer: None,
                    }
                }
                None => {
                    // Its plane is placed rather than its triangles, so its outline from above stays its own.
                    let placed = placement.take();
                    let frame = placed.map_or(frame, |axes| axes.holding(frame));
                    let capped = match lattice_cap {
                        Some(cap) => vec![cap],
                        None => caps(&regions)?,
                    };
                    let (tris, caps) = if surface {
                        let mut tris = Vec::new();
                        for (points, faces) in capped {
                            tris.extend(faces.into_iter().map(|face| face.map(|i| frame.point(points[i], from))));
                        }
                        let count = tris.len();
                        (tris, count)
                    } else {
                        sweep_capped(&regions, from, to, &frame, &capped)?
                    };
                    let (bottom, top) = heights(&tris);
                    // Seen from above: on a level plane, the profile where it lies (one loop); else the hull of what it sweeps.
                    let outline = match regions.as_slice() {
                        [one] if frame.z[0].abs() < 1e-12 && frame.z[1].abs() < 1e-12 => {
                            let mut ring: Vec<P2> = one.outer.iter().map(|p| frame.point(*p, 0.0)).map(|q| P2(q[0], q[1])).collect();
                            if crate::geom::area(&ring) < 0.0 {
                                ring.reverse();
                            }
                            ring
                        }
                        _ => crate::geom::hull(tris.iter().flatten().map(|p| P2(p[0], p[1])).collect()),
                    };
                    let mut holes = Vec::new();
                    if let [one] = regions.as_slice()
                        && frame.z[0].abs() < 1e-12
                        && frame.z[1].abs() < 1e-12
                    {
                        for h in &one.holes {
                            let mut ring: Vec<P2> = h.iter().map(|p| frame.point(*p, 0.)).map(|p| P2(p[0], p[1])).collect();
                            if crate::geom::area(&ring) > 0. {
                                ring.reverse();
                            }
                            holes.push(ring);
                        }
                    }
                    let round = form.circle().is_some() && frame.keeps_circles();
                    if placed.is_some() {
                        transform::within(&tris)?;
                    }
                    Piece {
                        tris,
                        caps,
                        outline,
                        holes,
                        bottom,
                        top,
                        material,
                        round,
                        surface,
                        no_volume: false,
                        vis: None,
                        shadow: Default::default(),
                        tint: None,
                        texture_map: None,
                        layer: None,
                    }
                }
            }
        };
        if let Some(axes) = placement {
            axes.place(&mut piece)?;
        }
        if let Some(map) = form.texture_map.as_deref()
            && let Some(projection) = map.projection(&mut num)?
        {
            piece.texture_map = Some(Box::new(projection));
        }
        Ok(Some(Piece { vis: form.visibility, shadow, tint, no_volume: form.no_volume, ..piece }))
    }

    /// Where each of its forms lies, sized by `values`, before any void cuts it: its place in
    /// `forms`, whether it is a void, and the box its solid fills in the object's own axes. A form
    /// that builds to nothing on its own — a formula it can't read, a profile with no area — is left
    /// out: what a warning tells is best worked out around it, not stopped by it.
    pub fn shapes(&self, values: &BTreeMap<String, Val>) -> Vec<Shape> {
        let Ok(f) = self.flexed(values) else { return Vec::new() };
        let mut read = HashMap::new();
        let mut out = Vec::new();
        for i in 0..f.forms.len() {
            let Some(piece) = f.solid(i, values, &mut read).ok().flatten() else {
                continue;
            };
            out.extend(Shape::of(i, f.forms[i].void, &piece.tris));
        }
        out
    }

    /// The voids a door's or a window's object cuts its wall with, sized by `values`, in its own axes: each void that reaches
    /// across into the wall (its `Wall Thickness` about y = 0) and cuts the host ([`Cuts::host`]: unless it says `forms`),
    /// whatever its place in the list, as Revit's do (F10d; before, only a void that cut none of the forms listed before it
    /// did). They are the opening's shape in the wall, in place of the rectangle of its `Width` and `Height`; none, of another
    /// category, or of an object with none, and the rectangle stands. A void that cuts the forms alone (a sash's light) cuts
    /// them and leaves the wall to the rest.
    pub fn host_voids(&self, values: &BTreeMap<String, Val>) -> Result<Vec<Vec<[P3; 3]>>, String> {
        if !self.category.hosted() || !self.forms.iter().any(|f| f.void && f.cuts().host()) {
            return Ok(Vec::new());
        }
        // Across the wall it stands in: one that doesn't reach the wall cuts nothing, and leaves the rectangle.
        let wall = wall_of(values);
        let f = self.flexed(values).map_err(|e| e.to_string())?;
        let mut read = HashMap::new();
        let mut out = Vec::new();
        for i in (0..f.forms.len()).filter(|i| f.forms[*i].void && f.forms[*i].cuts().host()) {
            let Some(piece) = f.solid(i, values, &mut read).map_err(|e| format!("form {}: {e}", i + 1))? else {
                continue;
            };
            if Shape::of(i, true, &piece.tris).is_some_and(|s| s.max[1] > -wall / 2.0 && s.min[1] < wall / 2.0) {
                out.push(piece.tris);
            }
        }
        Ok(out)
    }

    /// The area, mm², its host-cutting voids take from its host: each straight extrusion's volume over its sweep, as its
    /// profile measures. None for an object with no such void, or one whose void isn't a straight extrusion.
    pub fn host_void_area(&self, values: &BTreeMap<String, Val>) -> Option<f64> {
        let f = self.flexed(values).ok()?;
        let mut read = HashMap::new();
        let mut area = 0.0;
        let mut any = false;
        for i in 0..f.forms.len() {
            let form = &f.forms[i];
            if !form.void || !form.cuts().host() {
                continue;
            }
            if form.kind() != forms::FormKind::Extrusion {
                return None;
            }
            let from = number(&form.from, values, &mut read).ok()?;
            let to = number(&form.to, values, &mut read).ok()?;
            let mut length = to - from;
            if let Some(axes) = form.placement(|e| number(e, values, &mut read)).ok()? {
                // How far across the wall it goes, where both its ends are square to that.
                let placed = axes.holding(self.frame(&form.host).ok()?);
                if placed.x[1].abs() > 1e-9 || placed.y[1].abs() > 1e-9 {
                    return None;
                }
                length *= placed.z[1].abs();
            }
            if !length.is_finite() || length <= 0.0 {
                return None;
            }
            let Some(piece) = f.solid(i, values, &mut read).ok()? else { continue };
            let volume = piece.tris.iter().map(|[a, b, c]| dot(*a, cross(*b, *c))).sum::<f64>() / 6.0;
            area += volume.abs() / length;
            any = true;
        }
        any.then_some(area)
    }

    /// The voids a component of it placed on a face cuts its host with (Place on Face), sized by `values`, in its own axes:
    /// each void that cuts the host ([`Cuts::host`]: `both` or `host`), whatever its place in the list, as a door's cuts its
    /// wall. Only an intersection with the host makes a cut.
    pub fn face_voids(&self, values: &BTreeMap<String, Val>) -> Result<Vec<Vec<[P3; 3]>>, String> {
        if self.adaptive.is_some() || !self.forms.iter().any(|f| f.void && f.cuts().host()) {
            return Ok(Vec::new());
        }
        let f = self.flexed(values).map_err(|e| e.to_string())?;
        let mut read = HashMap::new();
        let mut out = Vec::new();
        for i in (0..f.forms.len()).filter(|i| f.forms[*i].void && f.forms[*i].cuts().host()) {
            if let Some(piece) = f.solid(i, values, &mut read).map_err(|e| format!("form {}: {e}", i + 1))?
                && Shape::of(i, true, &piece.tris).is_some()
            {
                out.push(piece.tris);
            }
        }
        Ok(out)
    }

    /// What's wrong with it, which a change may not go ahead with, and what's worth knowing, which
    /// doesn't stop it: every finding, not only the first, so they're fixed in one go.
    pub fn problems(&self, has_material: &dyn Fn(&str) -> bool) -> (Vec<String>, Vec<String>) {
        validate::problems(self, has_material)
    }

    /// Each name its formulas say that isn't one of its parameters, a line each: what a command changing it refuses
    /// ([`ObjectDefinition::problems`]) and what opening a file that holds it warns of.
    pub fn unknown_names(&self) -> Vec<String> {
        validate::unknown_said(self)
    }
}

/// `e` as a number: itself, or its formula worked out over `values`; `read`, the formulas as read already.
/// The names between braces in a label's `value`: `{Circuit}` reads the parameter `Circuit`.
/// The parameters a label's value names in `{...}`, in the order it reads them; why it isn't a label's value, if it isn't.
pub fn label_parameters(value: &str) -> Result<Vec<&str>, String> {
    fields(value)
}

/// Expand character styles together with each field, even when two values change length
/// in opposite directions. A substituted value inherits the format of its opening brace.
fn runs_after_fields(l: &Label, mut expand: impl FnMut(&str) -> Result<String, String>) -> Result<Vec<crate::text::Run>, String> {
    if l.runs.is_empty() || !l.value.contains('{') {
        return Ok(l.runs.clone());
    }
    let old = crate::text::formats(&l.runs, l.value.chars().count());
    let mut now = Vec::new();
    let mut offset = 0;
    let mut rest = l.value.as_str();
    while let Some(open) = rest.find('{') {
        let end = rest[open..].find('}').ok_or("unfinished text field")? + open + 1;
        let start = offset + rest[..open].chars().count();
        now.extend_from_slice(&old[offset..start]);
        let field = &rest[open..end];
        now.extend(std::iter::repeat_n(old[start].clone(), expand(field)?.chars().count()));
        offset = start + field.chars().count();
        rest = &rest[end..];
    }
    now.extend_from_slice(&old[offset..]);
    Ok(crate::text::runs(&now))
}

/// A plain parameter, or a numeric field with an explicit format, e.g. `{Width:%5.1}`.
fn field(inner: &str) -> (&str, Option<&str>) {
    match inner.split_once(":%") {
        Some((name, _)) => (name.trim(), Some(&inner[name.len() + 1..])),
        None => (inner.trim(), None),
    }
}

fn fields(value: &str) -> Result<Vec<&str>, String> {
    let (mut out, mut rest) = (Vec::new(), value);
    while let Some(open) = rest.find('{') {
        let Some(close) = rest[open..].find('}') else {
            return Err("its text has a `{` with no `}` to close it".into());
        };
        let (name, spec) = field(&rest[open + 1..open + close]);
        if let Some(spec) = spec {
            openarchistudio_oas::number::dimension(spec, 0.)?;
        }
        out.push(name);
        rest = &rest[open + close + 1..];
    }
    Ok(out)
}

/// A label's `value` with each `{Parameter}` replaced by that parameter's value: a number as plainly as it reads (3, 2.5), an
/// area in m² and a volume in m³, words (a material's name, text) as they are.
fn said_text(value: &str, values: &BTreeMap<String, Val>, parameters: &[Parameter]) -> Result<String, String> {
    said_text_in(value, values, parameters, true, false)
}

/// [`said_text`], a name the object hasn't left in braces: an editor draws a label while it is being typed, and the object's
/// check is what refuses it on load.
pub(super) fn said_text_or_placeholder(value: &str, values: &BTreeMap<String, Val>, parameters: &[Parameter]) -> Result<String, String> {
    said_text_in(value, values, parameters, false, true)
}

fn said_text_in(
    value: &str,
    values: &BTreeMap<String, Val>,
    parameters: &[Parameter],
    filled: bool,
    placeholder: bool,
) -> Result<String, String> {
    let mut out = String::new();
    let mut rest = value;
    for name in fields(value)? {
        let Some(open) = rest.find('{') else { break };
        out.push_str(&rest[..open]);
        let close = rest[open..].find('}').unwrap_or(0) + open;
        let (_, spec) = field(&rest[open + 1..close]);
        rest = &rest[close + 1..];
        match values.get(name) {
            Some(Val::Number(x)) if spec.is_some() => {
                out.push_str(&openarchistudio_oas::number::dimension(spec.unwrap_or_default(), *x)?);
            }
            Some(Val::Text(_)) if spec.is_some() => return Err(format!("its number format needs a numeric parameter, got `{name}`")),
            Some(Val::Number(x)) => {
                // An area or a volume in m² or m³, as schedules show them.
                let x = match parameters.iter().find(|p| p.name == name).map(|p| p.kind) {
                    Some(Kind::Area) => x / 1e6,
                    Some(Kind::Volume) => x / 1e9,
                    _ => *x,
                };
                let plain = format!("{x:.3}");
                out.push_str(plain.trim_end_matches('0').trim_end_matches('.'));
            }
            Some(Val::Text(t)) => out.push_str(t),
            None if placeholder => out.push_str(&format!("{{{name}}}")),
            None => return Err(format!("its text reads `{{{name}}}`, which isn't one of the object's parameters")),
        }
        if out.chars().count() > MAX_TEXT {
            break;
        }
    }
    out.push_str(rest);
    if filled && out.trim().is_empty() {
        return Err("its text is empty; give it a `value` with something to letter".into());
    }
    if out.chars().count() > MAX_TEXT {
        return Err(format!("its text is longer than {MAX_TEXT} characters"));
    }
    Ok(out)
}

/// `text` in our lettering, capitals `height` tall, `at` the middle of its line vertically and, as `align` says, its start,
/// middle or end (y up), as polylines.
pub fn lettering(text: &str, at: P2, height: f64, align: Align) -> Vec<Vec<P2>> {
    let h = height as f32;
    let width = f64::from(font::width(text, h));
    let left = at.0
        - match align {
            Align::Left | Align::Justify => 0.0,
            Align::Center => width / 2.0,
            Align::Right => width,
        };
    font::strokes(text, 0.0, 0.0, h)
        .into_iter()
        .map(|line| line.into_iter().map(|(x, y)| P2(left + f64::from(x), at.1 - height / 2.0 - f64::from(y))).collect())
        .collect()
}

/// What `e` is worth for `values`: a number, or a formula worked out.
pub fn worth(e: &Expr, values: &BTreeMap<String, Val>) -> Result<f64, String> {
    number(e, values, &mut HashMap::new())
}

pub fn number<'a>(e: &'a Expr, values: &BTreeMap<String, Val>, read: &mut HashMap<&'a str, Result<Node, String>>) -> Result<f64, String> {
    numeric(e, values, read, None)
}

fn numeric<'a>(
    e: &'a Expr,
    values: &BTreeMap<String, Val>,
    read: &mut HashMap<&'a str, Result<Node, String>>,
    prepared: Option<(&PreparedLocals, usize)>,
) -> Result<f64, String> {
    let x = match e {
        Expr::Number(x) => *x,
        Expr::Formula(f) => {
            let node = match prepared.and_then(|(p, index)| p.node(index, f)) {
                Some(node) => node,
                None => read.entry(f.as_str()).or_insert_with(|| parse(f)).as_ref().map_err(Clone::clone)?,
            };
            worked(f, node, &mut |n: &str| match values.get(n) {
                Some(Val::Number(x)) => Ok(*x),
                Some(Val::Text(_)) => Err(format!("`{n}` is words (a material, text, a URL), not a number")),
                None => Err(format!("`{n}` isn't one of its parameters")),
            })?
        }
    };
    if x.is_finite() && x.abs() <= MAX_COORD { Ok(x) } else { Err(format!("{x} is not a usable number")) }
}

/// Three numbers or formulas, worked out.
fn point<'a>(
    v: &'a [Expr; 3],
    values: &BTreeMap<String, Val>,
    read: &mut HashMap<&'a str, Result<Node, String>>,
) -> Result<[f64; 3], String> {
    Ok([number(&v[0], values, read)?, number(&v[1], values, read)?, number(&v[2], values, read)?])
}

/// How low and how high `tris` reach.
pub fn heights(tris: &[[P3; 3]]) -> (f64, f64) {
    tris.iter().flatten().fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), p| (lo.min(p[2]), hi.max(p[2])))
}

/// The triangles that cap a profile `ring`, counter-clockwise; or why it can't be capped: it crosses itself.
fn cap(ring: &[P2]) -> Result<Vec<[usize; 3]>, String> {
    let pt = |i: usize| ring.get(i).copied().unwrap_or_default();
    let caps = crate::geom::triangulate(ring);
    let covered: f64 = caps.iter().map(|[a, b, c]| (pt(*b) - pt(*a)).cross(pt(*c) - pt(*a)) / 2.0).sum();
    let area = crate::geom::area(ring);
    if (covered - area).abs() > 1e-6 * area + 1e-3 {
        return Err("its profile crosses itself".into());
    }
    Ok(caps)
}

/// A loop's cap: its corners, and its triangles as three of them each.
type Capped = (Vec<P2>, Vec<[usize; 3]>);

/// The triangles that cap each loop of a profile, counter-clockwise, with the corners they index: a loop without holes as
/// [`cap`] caps it (as a profile from before sketches was), one with holes by the constrained triangulation, round them.
fn caps(regions: &[crate::geom::Region]) -> Result<Vec<Capped>, String> {
    regions
        .iter()
        .map(|r| {
            if r.holes.is_empty() {
                Ok((r.outer.clone(), cap(&r.outer)?))
            } else {
                let t = crate::triangulation::constrained(&r.outer, &r.holes, &[], &[])
                    .map_err(|e| format!("its profile can't be capped: {e}"))?;
                Ok((t.points, t.triangles))
            }
        })
        .collect()
}

/// Every ring of `regions`: each outline (counter-clockwise), then its holes (clockwise).
fn rings(regions: &[crate::geom::Region]) -> impl Iterator<Item = &Vec<P2>> {
    regions.iter().flat_map(|r| std::iter::once(&r.outer).chain(&r.holes))
}

/// `regions`, each outline counter-clockwise and its holes clockwise in `frame`'s plane, swept along its normal from `from`
/// to `to`: their caps, then their sides, every triangle turned out; and how many the caps take.
pub fn sweep(regions: &[crate::geom::Region], from: f64, to: f64, frame: &Frame) -> Result<(Vec<[P3; 3]>, usize), String> {
    sweep_capped(regions, from, to, frame, &caps(regions)?)
}

fn sweep_capped(
    regions: &[crate::geom::Region],
    from: f64,
    to: f64,
    frame: &Frame,
    capped: &[Capped],
) -> Result<(Vec<[P3; 3]>, usize), String> {
    // A normal that points down the object's axis it lies most along (Center (Front/Back)'s, -y) is swept the axis' own way,
    // in the frame mirrored: the same solid, its triangles as they were when such a form named `xz`.
    let k = (1..3).fold(0, |k, i| if frame.z[i].abs() > frame.z[k].abs() { i } else { k });
    let (frame, from, to) = if frame.z[k] < 0.0 { (Frame { z: frame.z.map(|x| -x), ..*frame }, -to, -from) } else { (*frame, from, to) };
    let at = |p: P2, t: f64| frame.point(p, t);
    let mut tris = Vec::new();
    for (points, caps) in capped {
        let pt = |i: usize| points.get(i).copied().unwrap_or_default();
        for &[a, b, c] in caps {
            tris.push([at(pt(a), to), at(pt(b), to), at(pt(c), to)]);
            tris.push([at(pt(a), from), at(pt(c), from), at(pt(b), from)]);
        }
    }
    let count = tris.len();
    for ring in rings(regions) {
        for (a, b) in crate::geom::ring_edges(ring) {
            let (a0, b0, a1, b1) = (at(a, from), at(b, from), at(a, to), at(b, to));
            tris.push([a0, b0, b1]);
            tris.push([a0, b1, a1]);
        }
    }
    // A mirrored frame (its normal not x × y) turns its triangles the other way to face out.
    if !frame.right_handed() {
        tris.iter_mut().for_each(|t| t.swap(1, 2));
    }
    Ok((tris, count))
}

/// `regions`, each outline counter-clockwise and its holes clockwise in `frame`'s plane, turned about the line through
/// `axis` (in that plane) from `from` to `to` degrees, right-handed from the axis' first point toward its second: its
/// triangles, every one turned out, a full turn's sides only and a part-turn's with its two ends capped; and its outline
/// seen from above.
fn revolve(
    regions: &[crate::geom::Region],
    [p0, p1]: [P2; 2],
    (from, to): (f64, f64),
    sides: usize,
    frame: &Frame,
) -> Result<(Vec<[P3; 3]>, Vec<P2>), String> {
    if p0.dist(p1) < 1e-6 {
        return Err("its axis starts and ends at one point: it needs a direction".into());
    }
    let capped = caps(regions)?;
    // Each corner's distance along the axis, and out from it to its left (none, on it).
    let (along, left) = ((p1 - p0).unit(), (p1 - p0).unit().perp());
    let reach_of = |c: P2| {
        let (t, r) = ((c - p0).dot(along), (c - p0).dot(left));
        (t, if r.abs() < 1e-6 { 0.0 } else { r })
    };
    let reach: Vec<(f64, f64)> = rings(regions).flatten().map(|c| reach_of(*c)).collect();
    let (least, most) = reach.iter().fold((0.0_f64, 0.0_f64), |(lo, hi), (_, r)| (lo.min(*r), hi.max(*r)));
    if least < 0.0 && most > 0.0 {
        return Err("its profile crosses its axis: draw it to one side of it".into());
    }
    if least == 0.0 && most == 0.0 {
        return Err("its profile lies along its axis: it needs some width off it".into());
    }
    // In 3D: along the axis (`u`), out from it (`n`), and the way a corner out to its left turns (`w`). One out to
    // the right turns the other way, which turns its triangles inside out.
    let (o, u, n) = (frame.point(p0, 0.0), frame.dir(along), frame.dir(left));
    let w = cross(u, n);
    let turn = to - from;
    let full = turn > 360.0 - 1e-9;
    let steps = (turn / 360.0 * sides as f64 - 1e-9).ceil().max(1.0) as usize;
    let angle = |k: usize| (from + turn * (if full { k % steps } else { k }) as f64 / steps as f64).to_radians().sin_cos();
    let at = |c: P2, k: usize| -> P3 {
        let (t, r) = reach_of(c);
        let (s, c) = angle(k);
        add(add(o, mul(u, t)), mul(add(mul(n, c), mul(w, s)), r)).map(|x| (x * 1e9).round() / 1e9 + 0.0)
    };
    let mut tris = Vec::new();
    let mut push = |t: [P3; 3]| {
        // A corner on the axis stays put as it turns, which leaves a side with no area.
        if t[0] != t[1] && t[1] != t[2] && t[0] != t[2] {
            tris.push(if least < 0.0 { [t[0], t[2], t[1]] } else { t });
        }
    };
    if !full {
        for (points, caps) in &capped {
            let pt = |i: usize| points.get(i).copied().unwrap_or_default();
            for &[a, b, c] in caps {
                push([at(pt(a), steps), at(pt(b), steps), at(pt(c), steps)]);
                push([at(pt(a), 0), at(pt(c), 0), at(pt(b), 0)]);
            }
        }
    }
    for ring in rings(regions) {
        for i in 0..ring.len() {
            let (a, b) = (ring[i], ring[(i + 1) % ring.len()]);
            for k in 0..steps {
                let (a0, b0, a1, b1) = (at(a, k), at(b, k), at(a, k + 1), at(b, k + 1));
                push([a0, b0, b1]);
                push([a0, b1, a1]);
            }
        }
    }
    // Seen from above, a part-turn about an upright axis is a slice of a ring from the profile's widest to its
    // narrowest; any other, the hull of what it comes to. ponytail: the hull stands for the outline of the rest.
    let outline = if u[0].abs() < 1e-9 && u[1].abs() < 1e-9 && !full {
        let inner = reach.iter().map(|(_, r)| r.abs()).fold(f64::INFINITY, f64::min);
        // A profile to the axis' right is out along minus `n`.
        let side = if least < 0.0 { -1.0 } else { 1.0 };
        let arc = |r: f64, k: usize| {
            let (s, c) = angle(k);
            P2(o[0] + side * r * (n[0] * c + w[0] * s), o[1] + side * r * (n[1] * c + w[1] * s))
        };
        let mut pts: Vec<P2> = (0..=steps).map(|k| arc(most.max(-least), k)).collect();
        if inner > 0.0 {
            pts.extend((0..=steps).rev().map(|k| arc(inner, k)));
        } else {
            pts.push(P2(o[0], o[1]));
        }
        if crate::geom::area(&pts) < 0.0 {
            pts.reverse();
        }
        pts
    } else {
        crate::geom::hull(tris.iter().flatten().map(|p| P2(p[0], p[1])).collect())
    };
    Ok((tris, outline))
}

/// Use the same coordinates for drawing and early view rejection. Mesh
/// vertices remain shared and in source coordinates until evaluation.
struct MeshPlacement {
    transform: Option<[P3; 2]>,
    lift: Option<[f64; 2]>,
}

impl MeshPlacement {
    fn read<'a>(form: &'a Form, mut num: impl FnMut(&'a Expr) -> Result<f64, String>) -> Result<Self, String> {
        let transform = if let Some([scale, origin]) = form.mesh_transform.as_deref() {
            let mut v = |p: &'a [Expr; 3]| -> Result<P3, String> { Ok([num(&p[0])?, num(&p[1])?, num(&p[2])?]) };
            let scale = v(scale)?;
            if scale.iter().any(|s| !s.is_finite() || s.abs() < 1e-9 || s.abs() > 1e9) {
                return Err("invalid mesh scale".into());
            }
            Some([scale, v(origin)?])
        } else {
            None
        };
        let lift = if let Some([level, distance]) = form.mesh_lift.as_deref() { Some([num(level)?, num(distance)?]) } else { None };
        Ok(Self { transform, lift })
    }

    fn point(&self, mut p: P3) -> Result<P3, String> {
        if let Some([level, distance]) = self.lift
            && p[2] > level
        {
            p[2] += distance;
            if p[2] <= level {
                return Err("lift folds a mesh back over its base".into());
            }
        }
        if let Some([scale, origin]) = self.transform {
            p = std::array::from_fn(|i| p[i] * scale[i] + origin[i]);
        }
        Ok(p)
    }
}

/// A form a file brought as triangles: its outline seen from above, the hull round them.
fn mesh(tris: &[[P3; 3]], material: String, placement: MeshPlacement, surface: bool) -> Result<Piece, String> {
    if tris.len() > MAX_TRIANGLES {
        return Err(format!("it has more than {MAX_TRIANGLES} triangles"));
    }
    let mut tris = tris.to_vec();
    if placement.transform.is_some() || placement.lift.is_some() {
        let mirrored = placement.transform.is_some_and(|[s, _]| s.iter().product::<f64>() < 0.);
        for face in &mut tris {
            for p in &mut *face {
                *p = placement.point(*p)?;
            }
            if mirrored {
                face.swap(1, 2);
            }
        }
    }
    if tris.iter().flatten().flatten().any(|x| !x.is_finite() || x.abs() > MAX_COORD) {
        return Err("a corner of it isn't a usable number".into());
    }
    surfaced(tris, material, surface)
}

/// Triangles as a piece: its outline seen from above, the hull round them.
fn surfaced(tris: Vec<[P3; 3]>, material: String, surface: bool) -> Result<Piece, String> {
    if tris.len() > MAX_TRIANGLES {
        return Err(format!("it has more than {MAX_TRIANGLES} triangles"));
    }
    let (bottom, top) = heights(&tris);
    // ponytail: the convex hull stands for its outline; trace its silhouette if hulls mislead.
    let outline = crate::geom::hull(tris.iter().flatten().map(|p| P2(p[0], p[1])).collect());
    Ok(Piece {
        caps: tris.len(),
        tris,
        outline,
        holes: Vec::new(),
        bottom,
        top,
        material,
        round: false,
        surface,
        no_volume: false,
        shadow: Default::default(),
        tint: None,
        texture_map: None,
        vis: None,
        layer: None,
    })
}

/// The doors and windows a new project starts with, in `language`: a single door, a double door, a sliding door, a
/// fixed window, a casement window and a sliding window, each with several sizes and saying how it opens. Their forms
/// stand in the opening's axes (x along the wall from the middle of the opening, y across it, 0 in the middle of the
/// wall and + toward its exterior, z up from the sill), and they take the thickness of the wall they're in,
/// `Wall Thickness`, as theirs.
pub fn hosted_library(language: crate::language::Language) -> Vec<(String, Value)> {
    use serde_json::json;
    // The subcategory a door's swing and a window's opening lines are drawn in, as Revit's: its English name, as `Width` is.
    const OPENING: &str = "Opening";
    let w = |s: &str| language.word(s).to_string();
    let (frame, depth, leaf) = (w(msg!("Frame Width")), w(msg!("Frame Depth")), w(msg!("Leaf Thickness")));
    let (frame_mat, leaf_mat, glass, metal, timber) =
        (w(msg!("Frame Material")), w(msg!("Leaf Material")), w(msg!("Glass")), w(msg!("Metal")), w("Timber"));
    let (width, height, wall, sill) = (WIDTH, HEIGHT, WALL, SILL);
    let size = |name: &str, value: f64| json!({"name": name, "value": value});
    let material = |name: &str, value: &str| json!({"name": name, "kind": "material", "value": value});
    // A box from `x.0` to `x.1` along, `y.0` to `y.1` across and `z.0` up to `z.1`, each a formula, made of `m`.
    let block = |x: [&str; 2], y: [&str; 2], z: [&str; 2], m: &str| json!({"profile": [[x[0], y[0]], [x[1], y[0]], [x[1], y[1]], [x[0], y[1]]], "from": z[0], "to": z[1], "material": m});
    // What draws a box, as `block` does.
    type Block<'a> = &'a dyn Fn([&str; 2], [&str; 2], [&str; 2], &str) -> Value;
    // The frame of a door: two jambs and a head across the wall's thickness, in the opening's width and height.
    let (left, right) = (format!("-{width} / 2 + {frame}"), format!("{width} / 2 - {frame}"));
    let (half_w, minus_half_w) = (format!("{width} / 2"), format!("-{width} / 2"));
    let (half_t, minus_half_t) = (format!("{wall} / 2"), format!("-{wall} / 2"));
    let upper = w(msg!("Top Transom Height"));
    let lower = w(msg!("Bottom Transom Height"));
    let count = w(msg!("Sash Count"));
    let under_head = format!("({height} - {frame} - {upper})");
    let jamb_top = format!("{height} - {frame}");
    let door_frame = |bx: Block<'_>| {
        vec![
            bx([&minus_half_w, &left], [&minus_half_t, &half_t], ["0", &jamb_top], &frame_mat),
            bx([&right, &half_w], [&minus_half_t, &half_t], ["0", &jamb_top], &frame_mat),
            bx([&minus_half_w, &half_w], [&minus_half_t, &half_t], [&jamb_top, height], &frame_mat),
        ]
    };
    let leaf_y = [format!("-{leaf} / 2"), format!("{leaf} / 2")];
    let (face_in, face_out) = (format!("-{leaf} / 2 - 55"), format!("{leaf} / 2 + 55"));
    let handle = |x: [&str; 2], bx: Block<'_>| {
        vec![bx(x, [&leaf_y[1], &face_out], ["1000", "1030"], &metal), bx(x, [&face_in, &leaf_y[0]], ["1000", "1030"], &metal)]
    };
    let sizes = |names: &[(&str, f64, f64)]| -> Value {
        names.iter().map(|(n, wd, h)| (n.to_string(), json!({width: wd, height: h}))).collect::<serde_json::Map<String, Value>>().into()
    };
    let mut out = Vec::new();

    // A single door, hinged on the jamb toward the wall's start and swinging to its exterior.
    let run = format!("{width} - 2 * {frame}");
    let mut forms = door_frame(&block);
    forms.push(block([&left, &right], [&leaf_y[0], &leaf_y[1]], ["0", &under_head], &leaf_mat));
    forms.extend(handle([&format!("{width} / 2 - {frame} - 120"), &format!("{width} / 2 - {frame} - 40")], &block));
    out.push((
        w(msg!("Single Door")),
        json!({
            "category": "door",
            "operation": "swing",
            "parameters": [size(width, 900.0), size(height, 2100.0), size(&frame, 50.0), size(&leaf, 40.0), material(&frame_mat, &timber), material(&leaf_mat, &timber)],
            "types": sizes(&[("900 x 2100", 900.0, 2100.0), ("800 x 2100", 800.0, 2100.0), ("1000 x 2100", 1000.0, 2100.0)]),
            "forms": forms,
            "symbols": [
                {"line": [[&left, &half_t], [&left, &format!("{wall} / 2 + {run}")]], "subcategory": OPENING},
                {"arc": {"centre": [&left, &half_t], "radius": &run, "from": 0, "to": 90}, "subcategory": OPENING}
            ]
        }),
    ));

    // A double door: two leaves, each hinged on its jamb, meeting in the middle.
    // Rails, stiles and infill follow both the selected type and the opening dimensions.
    let stile = w(msg!("Stile Width"));
    let rail = w(msg!("Panel Height"));
    for (name, light) in [(w(msg!("Glazed Door")), true), (w(msg!("Panel Door")), false)] {
        let mut forms = door_frame(&block);
        let x1 = format!("{left} + {stile}");
        let x2 = format!("{right} - {stile}");
        let z = format!("{under_head} - {stile}");
        let y = [&leaf_y[0][..], &leaf_y[1][..]];
        for span in [[&left, &x1], [&x2, &right]] {
            forms.push(block([span[0], span[1]], y, ["0", &under_head], &leaf_mat));
        }
        forms.push(block([&x1, &x2], y, ["0", &rail], &leaf_mat));
        forms.push(block([&x1, &x2], y, [&z, &under_head], &leaf_mat));
        let (inset, surface) = if light { (["-4", "4"], &glass) } else { (["-10", "10"], &leaf_mat) };
        forms.push(block([&x1, &x2], inset, [&rail, &z], surface));
        forms.extend(handle([&format!("{right} - 100"), &format!("{right} - 30")], &block));
        out.push((
            name,
            json!({
                "category":"door", "operation":"swing",
                "parameters":[size(width,900.0),size(height,2100.0),size(&frame,50.0),size(&leaf,44.0),size(&stile,115.0),
                    size(&rail,if light {350.0} else {680.0}),material(&leaf_mat,&timber),material(&frame_mat,&timber)],
                "types":sizes(&[("700 x 2000",700.0,2000.0),("800 x 2100",800.0,2100.0),("900 x 2100",900.0,2100.0),
                    ("1000 x 2200",1000.0,2200.0),("1100 x 2400",1100.0,2400.0)]),
                "forms":forms,
                "symbols":[{"line":[[&left,&half_t],[&left,&format!("{wall} / 2 + {run}")]],"subcategory":OPENING},
                    {"arc":{"centre":[&left,&half_t],"radius":&run,"from":0,"to":90},"subcategory":OPENING}]
            }),
        ));
    }

    let each = format!("({width} - 2 * {frame}) / 2");
    let mut forms = door_frame(&block);
    forms.push(block([&left, "-1"], [&leaf_y[0], &leaf_y[1]], ["0", &under_head], &leaf_mat));
    forms.push(block(["1", &right], [&leaf_y[0], &leaf_y[1]], ["0", &under_head], &leaf_mat));
    forms.extend(handle(["-120", "-40"], &block));
    forms.extend(handle(["40", "120"], &block));
    out.push((
        w(msg!("Double Door")),
        json!({
            "category": "door",
            "operation": "double-swing",
            "parameters": [size(width, 1500.0), size(height, 2100.0), size(&frame, 50.0), size(&leaf, 40.0), material(&frame_mat, &timber), material(&leaf_mat, &timber)],
            "types": sizes(&[("1500 x 2100", 1500.0, 2100.0), ("1200 x 2100", 1200.0, 2100.0), ("1800 x 2100", 1800.0, 2100.0)]),
            "forms": forms,
            "symbols": [
                {"line": [[&left, &half_t], [&left, &format!("{wall} / 2 + {each}")]], "subcategory": OPENING},
                {"arc": {"centre": [&left, &half_t], "radius": &each, "from": 0, "to": 90}, "subcategory": OPENING},
                {"line": [[&right, &half_t], [&right, &format!("{wall} / 2 + {each}")]], "subcategory": OPENING},
                {"arc": {"centre": [&right, &half_t], "radius": &each, "from": 90, "to": 180}, "subcategory": OPENING}
            ]
        }),
    ));

    // A sliding door (porta de correr): two leaves on two tracks in the frame, overlapping 50 in the middle; the one
    // toward the exterior slides past the other. The plan draws each leaf on its track.
    let (past_l, past_r) = ("25", "-25");
    let inner_track = [format!("-{leaf} - 5"), "-5".to_string()];
    let outer_track = ["5".to_string(), format!("{leaf} + 5")];
    let (inner_y, outer_y) = (format!("-{leaf} / 2 - 5"), format!("{leaf} / 2 + 5"));
    let mut forms = door_frame(&block);
    forms.push(block([&left, past_l], [&inner_track[0], &inner_track[1]], ["0", &under_head], &leaf_mat));
    forms.push(block([past_r, &right], [&outer_track[0], &outer_track[1]], ["0", &under_head], &leaf_mat));
    forms.push(block(["15", "55"], [&outer_track[1], &format!("{leaf} + 30")], ["1000", "1150"], &metal));
    out.push((
        w(msg!("Sliding Door")),
        json!({
            "category": "door",
            "operation": "sliding",
            "parameters": [size(width, 2000.0), size(height, 2100.0), size(&frame, 50.0), size(&leaf, 40.0), material(&frame_mat, &metal), material(&leaf_mat, &glass)],
            "types": sizes(&[("2000 x 2100", 2000.0, 2100.0), ("1500 x 2100", 1500.0, 2100.0), ("2400 x 2100", 2400.0, 2100.0)]),
            "forms": forms,
            "symbols": [
                {"line": [[&left, &inner_y], [past_l, &inner_y]], "subcategory": OPENING},
                {"line": [[past_r, &outer_y], [&right, &outer_y]], "subcategory": OPENING}
            ]
        }),
    ));

    // The frame of a window: its jambs, its head and its sill, as deep as it says or as the wall is, if that's less.
    let deep = format!("min({depth}, {wall})");
    let (half_d, minus_half_d) = (format!("{deep} / 2"), format!("-{deep} / 2"));
    let (inner_l, inner_r, inner_b, inner_t) = (left.clone(), right.clone(), format!("({frame} + {lower})"), under_head.clone());
    let window_frame = |bx: Block<'_>| {
        vec![
            bx([&minus_half_w, &inner_l], [&minus_half_d, &half_d], ["0", height], &frame_mat),
            bx([&inner_r, &half_w], [&minus_half_d, &half_d], ["0", height], &frame_mat),
            bx([&inner_l, &inner_r], [&minus_half_d, &half_d], [&jamb_top, height], &frame_mat),
            bx([&inner_l, &inner_r], [&minus_half_d, &half_d], ["0", &frame], &frame_mat),
        ]
    };
    let window_sizes = sizes(&[("1200 x 1500", 1200.0, 1500.0), ("600 x 900", 600.0, 900.0), ("1800 x 1200", 1800.0, 1200.0)]);
    let mut types = window_sizes.clone();
    if let Some(t) = types.as_object_mut() {
        for (name, at) in [("600 x 900", 1100.0), ("1800 x 1200", 1000.0)] {
            if let Some(Value::Object(set)) = t.get_mut(name) {
                set.insert(sill.into(), json!(at));
            }
        }
    }
    let pane = |x: [&str; 2], z: [&str; 2]| block(x, ["-3", "3"], z, &glass);

    // A fixed window: its frame round one pane.
    let mut forms = window_frame(&block);
    forms.push(pane([&inner_l, &inner_r], [&inner_b, &inner_t]));
    out.push((
        w(msg!("Fixed Window")),
        json!({
            "category": "window",
            "operation": "fixed",
            "parameters": [size(width, 1200.0), size(height, 1500.0), size(sill, 900.0), size(&frame, 50.0), size(&depth, 90.0), material(&frame_mat, &timber)],
            "types": types.clone(),
            "forms": forms
        }),
    ));

    // A casement window: two sashes meeting in the middle, each a box with a void through it, its bars 40 wide
    // (20 where the sashes meet), and its pane after the void, so the void leaves it whole; the void cuts the sash alone.
    let mut forms = window_frame(&block);
    // Divide the clear opening, so changing the frame never moves the perimeter.
    let mullion = w(msg!("Mullion Width"));
    for (columns, rows) in [(2, 1), (3, 1), (4, 1), (2, 2), (3, 2), (4, 2), (3, 3)] {
        let mut forms = window_frame(&block);
        let mut symbols = Vec::new();
        let pitch = |span: &str, count| format!("(({span} - 2 * {frame} + {mullion}) / {count})");
        let u = pitch(width, columns);
        let v = pitch(&format!("{height} - {lower} - {upper}"), rows);
        for col in 0..columns {
            let start = format!("{inner_l} + {col} * {u}");
            let stop = format!("{start} + {u} - {mullion}");
            if col > 0 {
                forms.push(block([&format!("{start} - {mullion}"), &start], [&minus_half_d, &half_d], [&inner_b, &inner_t], &frame_mat));
                symbols.push(json!({"line":[[&start,&minus_half_d],[&start,&half_d]],"subcategory":OPENING}));
            }
            for row in 0..rows {
                let bottom = format!("{inner_b} + {row} * {v}");
                let high = format!("{bottom} + {v} - {mullion}");
                if row > 0 {
                    forms.push(block([&start, &stop], [&minus_half_d, &half_d], [&format!("{bottom} - {mullion}"), &bottom], &frame_mat));
                }
                forms.push(pane([&start, &stop], [&bottom, &high]));
            }
        }
        let mut sizes = serde_json::Map::new();
        for (bay, h) in [(400, 1200), (500, 1500), (600, 1500), (750, 1800), (900, 2100)] {
            let x = columns * bay;
            sizes.insert(format!("{x} x {h}"), json!({width:x,height:h,sill:if h>1800 {450} else {900}}));
        }
        out.push((
            format!("{} {columns} × {rows}", w(msg!("Divided Window"))),
            json!({
                "category":"window","operation":"fixed","parameters":[size(width,1500.0),size(height,1500.0),size(sill,900.0),
                    size(&frame,50.0),size(&depth,90.0),size(&mullion,60.0),material(&frame_mat,&metal)],
                "types":sizes,"forms":forms,"symbols":symbols
            }),
        ));
    }

    let sash = |outer: [&str; 2], bars: [&str; 2]| -> Vec<Value> {
        let inside = [format!("({}) + {}", outer[0], bars[0]), format!("({}) - {}", outer[1], bars[1])];
        let (low, high) = (format!("{inner_b} + 40"), format!("{inner_t} - 40"));
        let mut hole = block([&inside[0], &inside[1]], ["-30", "30"], [&low, &high], "");
        hole["void"] = json!(true);
        // The sash's light: it cuts the sash, and leaves the wall to the opening's rectangle (F10d).
        hole["cuts"] = json!("forms");
        vec![block(outer, ["-20", "20"], [&inner_b, &inner_t], &frame_mat), hole, pane([&inside[0], &inside[1]], [&low, &high])]
    };
    for i in 0..4 {
        let start = format!("({inner_l}) + {i} * ({run}) / {count} + {}", if i == 0 { 0 } else { 1 });
        let end = format!("({inner_l}) + {} * ({run}) / {count} - if({count} < {},0,1)", i + 1, i + 2);
        let far_stile = format!("if({count} < {},40,20)", i + 2);
        let mut leaf = sash([&start, &end], [if i == 0 { "40" } else { "20" }, &far_stile]);
        for form in &mut leaf {
            if i >= 1 {
                form["visible"] = json!(format!("{count} > {i}"));
            }
        }
        forms.extend(leaf);
    }
    out.push((
        w(msg!("Casement Window")),
        json!({
            "category": "window",
            "operation": "double-swing",
            "parameters": [size(width, 1200.0), size(height, 1500.0), size(sill, 900.0), size(&frame, 50.0), size(&depth, 90.0), material(&frame_mat, &timber)],
            "types": types.clone(),
            "forms": forms
        }),
    ));

    // A sliding window (janela de correr): two sashes on two tracks, each a frame of bars 40 wide round its pane,
    // overlapping 40 in the middle; the one toward the exterior slides past the other.
    let mut forms = window_frame(&block);
    let (low, high) = (format!("{inner_b} + 40"), format!("{inner_t} - 40"));
    let sliding_sash = |x: [&str; 2], y: [&str; 2]| -> Vec<Value> {
        let (stile_l, stile_r) = (format!("({}) + 40", x[0]), format!("({}) - 40", x[1]));
        let middle = format!("(({}) + ({})) / 2", y[0], y[1]);
        let pane_y = [format!("{middle} - 3"), format!("{middle} + 3")];
        vec![
            block([x[0], &stile_l], y, [&inner_b, &inner_t], &frame_mat),
            block([&stile_r, x[1]], y, [&inner_b, &inner_t], &frame_mat),
            block([&stile_l, &stile_r], y, [&inner_b, &low], &frame_mat),
            block([&stile_l, &stile_r], y, [&high, &inner_t], &frame_mat),
            block([&stile_l, &stile_r], [&pane_y[0], &pane_y[1]], [&low, &high], &glass),
        ]
    };
    let (track_in, track_out) = ([format!("-{deep} / 2 + 5"), "-2".to_string()], ["2".to_string(), format!("{deep} / 2 - 5")]);
    forms.extend(sliding_sash([&inner_l, "20"], [&track_in[0], &track_in[1]]));
    forms.extend(sliding_sash(["-20", &inner_r], [&track_out[0], &track_out[1]]));
    let (in_y, out_y) = (format!("-{deep} / 4"), format!("{deep} / 4"));
    out.push((
        w(msg!("Sliding Window")),
        json!({
            "category": "window",
            "operation": "sliding",
            "parameters": [size(width, 1200.0), size(height, 1500.0), size(sill, 900.0), size(&frame, 50.0), size(&depth, 90.0), material(&frame_mat, &metal)],
            "types": types,
            "forms": forms,
            "symbols": [
                {"line": [[&inner_l, &in_y], ["20", &in_y]], "subcategory": OPENING},
                {"line": [["-20", &out_y], [&inner_r, &out_y]], "subcategory": OPENING}
            ]
        }),
    ));
    // Rotation is part of the definition so the model, preview and exports use the
    // same opening. Rotate glazing, hardware and voids together about the jamb.
    let rotate = |forms: &mut [Value], pivot: &str, a: &str| {
        for form in forms {
            let Some(profile) = form["profile"].as_array_mut() else { continue };
            for pt in profile {
                let (Some(x), Some(y)) = (pt[0].as_str(), pt[1].as_str()) else { continue };
                *pt = json!([
                    format!("({pivot}) + (({x}) - ({pivot})) * cos({a}) - ({y}) * sin({a})"),
                    format!("(({x}) - ({pivot})) * sin({a}) + ({y}) * cos({a})")
                ]);
            }
        }
    };
    let plan = w(msg!("Plan Opening Angle"));
    let model = w(msg!("Model Opening Angle"));
    let handle_z = w(msg!("Handle Height"));
    let angle = |name: &str, v: f64| json!({"name":name,"kind":"angle","value":v});
    let left_angle = w(msg!("Left Sash Angle"));
    let right_angle = w(msg!("Right Sash Angle"));
    let board = w(msg!("Sill Board"));
    let projection = w(msg!("Sill Projection"));
    let thickness = w(msg!("Sill Thickness"));
    let extension = w(msg!("Sill Extension"));
    let finish = w(msg!("Sill Material"));
    for (_, part) in &mut out {
        match (part["category"].as_str(), part["operation"].as_str()) {
            (Some("door"), Some("swing")) => {
                let Some(inputs) = part["parameters"].as_array_mut() else { continue };
                inputs.extend([angle(&plan, 90.), angle(&model, 0.), size(&handle_z, 1000.)]);
                let Some(forms) = part["forms"].as_array_mut() else { continue };
                for form in forms.iter_mut().rev().take(2) {
                    form["from"] = json!(handle_z);
                    form["to"] = json!(format!("{handle_z} + 30"));
                }
                rotate(&mut forms[3..], &left, &model);
                part["symbols"][0]["line"][1] =
                    json!([format!("({left}) + ({run}) * cos({plan})"), format!("({half_t}) + ({run}) * sin({plan})")]);
                part["symbols"][1]["arc"]["to"] = json!(plan);
                part["symbols"][1]["visible"] = json!(format!("{plan} > 0"));
            }
            (Some("door"), Some("double-swing")) => {
                let Some(inputs) = part["parameters"].as_array_mut() else { continue };
                inputs.extend([angle(&plan, 90.), angle(&model, 0.), size(&handle_z, 1000.)]);
                let Some(forms) = part["forms"].as_array_mut() else { continue };
                for form in &mut forms[5..] {
                    form["from"] = json!(handle_z);
                    form["to"] = json!(format!("{handle_z} + 30"));
                }
                for range in [3..4, 5..7] {
                    rotate(&mut forms[range], &left, &model);
                }
                for range in [4..5, 7..9] {
                    rotate(&mut forms[range], &right, &format!("-{model}"));
                }
                for (i, pivot, sign) in [(0, &left, "+"), (2, &right, "-")] {
                    part["symbols"][i]["line"][1] =
                        json!([format!("({pivot}) {sign} ({each}) * cos({plan})"), format!("({half_t}) + ({each}) * sin({plan})")]);
                    part["symbols"][i + 1]["visible"] = json!(format!("{plan} > 0"));
                }
                part["symbols"][1]["arc"]["to"] = json!(plan);
                part["symbols"][3]["arc"]["from"] = json!(format!("180 - {plan}"));
            }
            (Some("window"), op) => {
                if op == Some("double-swing") {
                    let Some(inputs) = part["parameters"].as_array_mut() else { continue };
                    inputs.push(json!({"name":count,"kind":"integer","value":2}));
                    inputs.extend([angle(&left_angle, 0.), angle(&right_angle, 0.), angle(&plan, 0.)]);
                    let Some(forms) = part["forms"].as_array_mut() else { continue };
                    let mut symbols = Vec::new();
                    for i in 0..4 {
                        let j = 4 + 3 * i;
                        let opens_left = i % 2 == 0;
                        let hinge = format!("({left}) + {} * ({run}) / {count}", if opens_left { i } else { i + 1 });
                        let a = if opens_left { left_angle.clone() } else { format!("-{right_angle}") };
                        rotate(&mut forms[j..j + 3], &hinge, &a);
                        let sign = if opens_left { "+" } else { "-" };
                        symbols.push(json!({"line":[[&hinge,"0"],[format!("({hinge}) {sign} ({run}) / {count} * cos({plan})"),format!("({run}) / {count} * sin({plan})")]],
                            "visible":format!("if({count} > {i},{plan} > 0,0)"),"subcategory":OPENING}));
                    }
                    part["symbols"] = json!(symbols);
                }
                let Some(inputs) = part["parameters"].as_array_mut() else { continue };
                inputs.extend([
                    json!({"name":board,"kind":"yesno","value":false}),
                    size(&projection, 30.),
                    size(&thickness, 25.),
                    size(&extension, 30.),
                    material(&finish, &timber),
                ]);
                let mut sill_board = block(
                    [&format!("{minus_half_w} - {extension}"), &format!("{half_w} + {extension}")],
                    [&format!("{minus_half_t} - {projection}"), &minus_half_d],
                    [&format!("-{thickness}"), "0"],
                    &finish,
                );
                sill_board["visible"] = json!(board);
                if let Some(forms) = part["forms"].as_array_mut() {
                    forms.push(sill_board);
                }
            }
            _ => {}
        }
        let window = part["category"] == "window";
        let mut extra = vec![size(&upper, 0.)];
        let mut accessories = vec![];
        let y = if window { [&minus_half_d[..], &half_d[..]] } else { [&minus_half_t[..], &half_t[..]] };
        let on = |mut piece: Value, when: String| {
            piece["visible"] = json!(when);
            piece
        };
        // The lite height is measured from the outside edge. Zero removes the
        // crossbar and the glass, leaving the full opening to the main leaves.
        let top_bar = format!("{height} - {upper}");
        accessories.push(on(block([&left, &right], y, [&under_head, &top_bar], &frame_mat), format!("{upper} > 0")));
        accessories.push(on(pane([&left, &right], [&top_bar, &format!("{height} - {frame}")]), format!("{upper} > 0")));
        if window {
            extra.push(size(&lower, 0.));
            accessories.push(on(block([&left, &right], y, [&lower, &inner_b], &frame_mat), format!("{lower} > 0")));
            accessories.push(on(pane([&left, &right], [&frame, &lower]), format!("{lower} > 0")));
        }
        let flag = |name: &str| json!({"name":name,"kind":"yesno","value":false});
        for (outer, names) in [
            (
                true,
                [
                    msg!("Outer Casing"),
                    msg!("Outer Side Width"),
                    msg!("Outer Head Width"),
                    msg!("Outer Casing Depth"),
                    msg!("Outer Casing Finish"),
                    msg!("Outer Bottom Casing"),
                ],
            ),
            (
                false,
                [
                    msg!("Inner Casing"),
                    msg!("Inner Side Width"),
                    msg!("Inner Head Width"),
                    msg!("Inner Casing Depth"),
                    msg!("Inner Casing Finish"),
                    msg!("Inner Bottom Casing"),
                ],
            ),
        ] {
            let [enabled, side, head, deep, mat, bottom] = names.map(w);
            extra.extend([flag(&enabled), size(&side, 65.), size(&head, 65.), size(&deep, 18.), material(&mat, &timber)]);
            let (same, other) = if outer {
                (w(msg!("Outer Equal Sides")), w(msg!("Outer Right Width")))
            } else {
                (w(msg!("Inner Equal Sides")), w(msg!("Inner Right Width")))
            };
            extra.extend([json!({"name":same,"kind":"yesno","value":true}), size(&other, 65.)]);
            let span_l = format!("{minus_half_w} - {side}");
            let span_r = format!("{half_w} + if({same}, {side}, {other})");
            let edges = if outer {
                [half_t.clone(), format!("{half_t} + {deep}")]
            } else {
                [format!("{minus_half_t} - {deep}"), minus_half_t.clone()]
            };
            let y = [edges[0].as_str(), edges[1].as_str()];
            for span in [[&span_l, &minus_half_w], [&half_w, &span_r]] {
                accessories.push(on(block([span[0], span[1]], y, ["0", height], &mat), enabled.clone()));
            }
            accessories.push(on(block([&span_l, &span_r], y, [height, &format!("{height} + {head}")], &mat), enabled.clone()));
            if window {
                extra.push(flag(&bottom));
                accessories.push(on(block([&span_l, &span_r], y, [&format!("-{head}"), "0"], &mat), format!("if({enabled},{bottom},0)")));
            }
        }
        if let Some(fields) = part["parameters"].as_array_mut() {
            fields.extend(extra);
        }
        if let Some(forms) = part["forms"].as_array_mut() {
            forms.extend(accessories);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn with<'a>(values: &'a [(&'a str, f64)]) -> impl FnMut(&str) -> Result<f64, String> + 'a {
        move |n: &str| values.iter().find(|(k, _)| *k == n).map(|(_, v)| *v).ok_or_else(|| format!("no `{n}`"))
    }

    #[test]
    fn plan_marker_nested_axes_skip_inactive_coordinates_and_validate_every_operand() {
        for (inactive, active, want) in [("and(2,0,Cross)", "and(2,1,Cross)", 0.), ("or(0,-1,Cross)", "or(0,0,Cross)", 1.)] {
            assert_eq!(names(inactive).unwrap(), ["Cross"]);
            assert_eq!(eval(inactive, &mut with(&[])).unwrap(), want);
            assert!(eval(active, &mut with(&[])).unwrap_err().contains("Cross"));
            assert!(names(&inactive.replace("Cross", "abs(1,2)")).is_err());
        }
    }

    #[test]
    fn formulas_read_as_revits_do() {
        let values = [("Width", 1000.0), ("Leg Height", 700.0)];
        for (formula, want) in [
            ("Width / 2 + 10", 510.0),
            ("2 + 3 * 4", 14.0),
            ("(2 + 3) * 4", 20.0),
            ("-Width + 1", -999.0),
            ("2 ^ 3 ^ 2", 512.0),
            ("Leg Height - 2*3", 694.0),
            ("if(Width > 1000, 4, 2)", 2.0),
            ("if(Width >= 1000, 4, 2)", 4.0),
            ("if (Width = 1000, 1, 0)", 1.0),
            ("not(Width < 1000)", 1.0),
            ("and(1, 0) + or(1, 0)", 1.0),
            ("sqrt(16) + abs(-2) + min(3, 5) + max(3, 5)", 14.0),
            ("round(2.5) + roundup(2.1) + rounddown(2.9)", 8.0),
            ("sin(30) + cos(60)", 1.0),
            ("pi() * 0", 0.0),
            // The branch not taken isn't worked out.
            ("if(Width > 0, 1, 1 / 0)", 1.0),
        ] {
            let got = eval(formula, &mut with(&values)).unwrap();
            assert!((got - want).abs() < 1e-9, "{formula}: {got}, not {want}");
        }
        for (formula, says) in [
            ("Width +", "`Width +`"),
            ("Nope + 1", "Nope"),
            ("1 / 0", "isn't a number"),
            ("sqrt(-1)", "isn't a number"),
            ("if(1, 2)", "if"),
            ("frobnicate(1)", "frobnicate"),
            ("2 3", "`2 3`"),
            ("", "empty"),
        ] {
            let e = eval(formula, &mut with(&values)).unwrap_err();
            assert!(e.contains(says), "{formula}: {e}");
        }
        // Nested past reason: refused, not a stack overflow.
        let deep = format!("{}1{}", "(".repeat(10_000), ")".repeat(10_000));
        assert!(eval(&deep, &mut with(&values)).unwrap_err().contains("deep"));
    }

    #[test]
    fn plan_order_resolves_each_level_and_survives_rename_save_and_repetition() {
        let mut f: ObjectDefinition = serde_json::from_value(json!({
            "category":"furniture","types":{"T":{}},
            "parameters":[{"name":"LevelChoice","kind":"number","value":1,"instance":true}],
            "symbols":[{"line":[[0,0],[10,0]],"order":"LevelChoice","repeat":[[2,0,10]]},
                       {"dot":{"centre":[0,0],"radius":1}}]
        }))
        .unwrap();
        f.check(&|_| true).unwrap();
        f.rename_parameter("LevelChoice", "Priority");
        let saved = serde_json::to_value(&f).unwrap();
        assert_eq!(saved["symbols"][0]["order"], "Priority");
        assert!(saved["symbols"][1].get("order").is_none());
        let opened: ObjectDefinition = serde_json::from_value(saved).unwrap();
        opened.check(&|_| true).unwrap();
        let levels = |value| {
            let values = opened.values("T", &BTreeMap::from([("Priority".into(), json!(value))])).unwrap();
            opened.marks_tagged(&values).map(|marks| marks.into_iter().map(|(_, _, ink)| ink.order).collect::<Vec<_>>())
        };
        for (value, level) in [(0.1, 10), (14., 10), (19., 20), (32., 30), (41., 40), (50., 50)] {
            assert_eq!(levels(value).unwrap(), [Some(level), Some(level), None]);
        }
        assert_eq!(levels(0.).unwrap(), [None; 3]);
        assert!(levels(51.).is_err());
    }

    /// A symbol's array draws it as often, and as far apart, as its formulas say, and only on a component.
    #[test]
    fn a_symbol_repeats_as_its_formulas_say() {
        let object = |repeat: serde_json::Value, category: &str| -> Result<ObjectDefinition, String> {
            let f: ObjectDefinition = serde_json::from_value(json!({
                "category": category, "types": {"T": {}}, "parameters": [{"name": "Width", "value": 1800, "instance": true}],
                "symbols": [{"line": [[0, 0], [0, 500]], "repeat": repeat}, {"dot": {"centre": [0, 0], "radius": 20}}],
            }))
            .map_err(|e| e.to_string())?;
            f.check(&|_| true).map(|()| f)
        };
        let f = object(json!([["max(1, rounddown(Width / 600))", "Width / 3", 0], [2, 0, 1000]]), "furniture").unwrap();
        let starts = |width: f64| -> Vec<P2> {
            let values = f.values("T", &BTreeMap::from([("Width".to_owned(), json!(width))])).unwrap();
            let marks = f.marks(&values).unwrap();
            assert!(matches!(marks.last(), Some(Mark::Dot { .. })));
            marks[..marks.len() - 1].iter().map(|m| m.points()[0]).collect()
        };
        let at = |points: &[(f64, f64)]| points.iter().map(|p| P2(p.0, p.1)).collect::<Vec<_>>();
        assert_eq!(starts(1800.), at(&[(0., 0.), (600., 0.), (1200., 0.), (0., 1000.), (600., 1000.), (1200., 1000.)]));
        assert_eq!(starts(500.), at(&[(0., 0.), (0., 1000.)]));
        let mut renamed = f.clone();
        renamed.rename_parameter("Width", "Length");
        assert_eq!(
            serde_json::to_value(&renamed.symbols[0].repeat).unwrap()[0],
            json!(["max(1, rounddown(Length / 600))", "Length / 3", 0.0])
        );
        for (repeat, why) in [
            (json!([[0, 10, 0]]), "count"),
            (json!([[2.5, 10, 0]]), "count"),
            (json!([[257, 10, 0]]), "count"),
            (json!([[2, 0, 0]]), "spacing"),
            (json!([[2, 1e30, 0]]), "usable"),
            (json!([[200, 1, 0], [200, 0, 1]]), "count"),
            (json!([[2, 1, 0], [2, 0, 1], [2, 1, 1]]), "axes"),
            (json!([[2, "Depth", 0]]), "Depth"),
        ] {
            let e = object(repeat, "furniture").unwrap_err();
            assert!(e.contains(why) && e.contains("symbol 1"), "{e}");
        }
        assert!(object(json!([[2, 10, 0]]), "annotation").unwrap_err().contains("annotation"));
    }

    #[test]
    fn a_round_fill_tracks_its_centre_and_radius_like_a_disc() {
        let mut f: ObjectDefinition = serde_json::from_value(json!({
            "parameters":[{"name":"R","value":35,"instance":true}],
            "types":{"T":{}},
            "symbols":[{"fill":{"rings":[],"circles":[{"centre":["R",0],"radius":"R / 2"}],"ground":-1}}]
        }))
        .unwrap();
        f.rename_parameter("R", "Size");
        for r in [35., 80.] {
            let values = f.values("T", &BTreeMap::from([("Size".into(), json!(r))])).unwrap();
            let Mark::Fill { rings, ground, .. } = &f.marks(&values).unwrap()[0] else { panic!() };
            assert_eq!(rings, &[disc(P2(r, 0.), r / 2.)]);
            assert_eq!(*ground, Some(Ground::Paper));
        }
    }

    #[test]
    fn plan_text_mixed_fields_keep_their_ink_face_and_height_as_values_change() {
        let mut f: ObjectDefinition = serde_json::from_value(json!({
            "parameters":[
                {"name":"Length","value":2,"instance":true},
                {"name":"Thick","kind":"yesno","value":true,"instance":true}
            ],
            "types":{"T":{}},
            "symbols":[{"text":{"at":[0,0],"height":2.5,"text_type":"Title",
                "value":"X{Length:%.0}Y",
                "overrides":{"run_styles":[{"size":"Length * 2","bold":"Thick","pen":"Length + 1"}]},
                "runs":[{"from":1,"to":13,"binding":0,"italic":true}]
            }}],
            "text_types":{"Title":{"font":"Arial","size":2.5}}
        }))
        .unwrap();
        f.rename_parameter("Length", "NewLength");
        f.check(&|_| true).unwrap();
        let data = serde_json::to_value(&f).unwrap();
        let reloaded: ObjectDefinition = serde_json::from_value(data.clone()).unwrap();
        for (number, thick, shown) in [(2, true, "X2Y"), (12, false, "X12Y")] {
            let input = BTreeMap::from([("NewLength".into(), json!(number)), ("Thick".into(), json!(thick))]);
            let values = reloaded.values("T", &input).unwrap();
            let marks = reloaded.marks(&values).unwrap();
            let [Mark::Label { text, layout, .. }] = marks.as_slice() else { panic!() };
            assert_eq!(text, shown);
            let [run] = layout.runs.as_slice() else { panic!() };
            assert_eq!((run.from, run.to), (1, shown.len() - 1));
            assert_eq!((run.bold, run.italic, run.size), (Some(thick), Some(true), Some(f64::from(number * 2))));
            assert_eq!(layout.pens, [LabelPen { from: 1, to: shown.len() - 1, pen: Some((number + 1) as u8) }]);
        }
        let mut bad = data;
        bad["symbols"][0]["text"]["runs"][0]["binding"] = json!(1);
        let invalid: ObjectDefinition = serde_json::from_value(bad).unwrap();
        assert!(invalid.check(&|_| true).unwrap_err().contains("run style"));
    }

    #[test]
    fn plan_text_mixed_empty_fields_never_read_an_unused_style() {
        let f: ObjectDefinition = serde_json::from_value(json!({
            "parameters":[{"name":"Show","kind":"yesno","value":false,"instance":true}],
            "types":{"T":{}},
            "symbols":[{"text":{"at":[0,0],"height":2.5,"text_type":"Title","value":"X{Word}",
                "overrides":{"run_styles":[{"size":"-1"}],"choices":{"Word":{"test":"Show","yes":"Y","no":""}}},
                "runs":[{"from":1,"to":7,"binding":0}]}}],
            "text_types":{"Title":{"font":"Arial","size":2.5}}
        }))
        .unwrap();
        let marks = |show| f.marks(&f.values("T", &BTreeMap::from([("Show".into(), json!(show))])).unwrap());
        assert!(matches!(&marks(false).unwrap()[0],Mark::Label {text,layout,..} if text == "X" && layout.runs.is_empty()));
        assert!(marks(true).unwrap_err().contains("run height"));
    }

    #[test]
    fn plan_text_conditional_fields_check_both_branches_and_allow_an_empty_value() {
        let mut f: ObjectDefinition = serde_json::from_value(json!({
          "parameters":[{"name":"Flag","kind":"yesno","value":false,"instance":true}],
          "types":{"T":{}},
          "symbols":[{"text":{"at":[0,0],"height":2.5,"text_type":"Title",
            "value":"{Word}", "overrides":{"choices":{
              "Word":{"test":"Flag","yes":"Объект {Number}","no":""},
              "Number":{"test":1,"yes":"{Flag:%.0}","no":"—"}
            }}}}],
          "text_types":{"Title":{"font":"Arial","size":2.5}}
        }))
        .unwrap();
        f.rename_parameter("Flag", "Show");
        let vals = |show| f.values("T", &BTreeMap::from([("Show".to_owned(), json!(show))])).unwrap();
        assert!(f.marks(&vals(false)).unwrap().is_empty());
        let shown = vals(true);
        assert!(matches!(&f.marks(&shown).unwrap()[0],Mark::Label{text,..} if text=="Объект 1"));
        f.check(&|_| true).unwrap();
        let mut data = serde_json::to_value(&f).unwrap();
        data["symbols"][0]["text"]["overrides"]["choices"]["Number"]["no"] = json!("{Word}");
        let f: ObjectDefinition = serde_json::from_value(data).unwrap();
        assert!(f.check(&|_| true).unwrap_err().contains("cyclic"));
    }

    #[test]
    fn plan_text_array_numbers_follow_the_count_and_auto_width() {
        let f: ObjectDefinition = serde_json::from_value(json!({
          "parameters":[{"name":"Count","kind":"integer","value":2,"instance":true}],
          "types":{"T":{}},
          "symbols":[{"repeat":[["Count",50,0]],"text":{"at":[0,0],"height":2.5,"text_type":"Title",
            "wrap":"Count-2", "value":"{Item} шт.", "runs":[{"from":0,"to":6,"bold":true}],
            "overrides":{"series":{"Item":["Count+7",2]}}}}],
          "text_types":{"Title":{"font":"Arial","size":2.5}}
        }))
        .unwrap();
        for (count, words) in [(2, vec!["9 шт.", "11 шт."]), (3, vec!["10 шт.", "12 шт.", "14 шт."])] {
            let values = f.values("T", &BTreeMap::from([("Count".to_owned(), json!(count))])).unwrap();
            let marks = f.marks(&values).unwrap();
            assert_eq!(marks.len(), words.len());
            for (mark, word) in marks.iter().zip(words) {
                let Mark::Label { text, layout, .. } = mark else { panic!() };
                assert_eq!(text, word);
                assert_eq!(layout.runs[0].to, word.find(' ').unwrap());
                assert_eq!(layout.wrap, (count > 2).then_some(1.));
            }
        }
    }

    #[test]
    fn plan_text_paragraph_alignment_and_stops_follow_the_input_and_keep_the_anchor() {
        let mut f: ObjectDefinition = serde_json::from_value(json!({
            "parameters":[{"name":"Inset","kind":"length","value":2,"instance":true}],
            "types":{"T":{}},
            "symbols":[{"text":{"at":[0,0],"height":2.5,"text_type":"Title","value":"A\tB\nC",
                "align":"center","wrap":50,"overrides":{"paragraphs":[
                    {"align":1,"indents":["Inset",1,3],"line_spacing":2,"tabs":[15,30]},
                    {"align":3,"indents":[0,0,5],"line_spacing":1.6}]}}}],
            "text_types":{"Title":{"font":"Arial","size":2.5}}
        }))
        .unwrap();
        f.rename_parameter("Inset", "Margin");
        for margin in [2., 5.] {
            let v = f.values("T", &BTreeMap::from([("Margin".to_owned(), json!(margin))])).unwrap();
            let Mark::Label { text, align, layout, .. } = &f.marks(&v).unwrap()[0] else { panic!() };
            let (block, x, _) = layout.paragraph_layout(layout.own.as_ref().unwrap(), text, *align);
            assert_eq!(x, 25.);
            let [a, b] = block.lines.as_slice() else { panic!() };
            assert_eq!(a.left, margin);
            assert_eq!(a.chars[2].x, 15.);
            assert_eq!(b.top, 5.);
            assert!((b.left + b.width - 45.).abs() < 1e-6);
        }
    }

    #[test]
    fn plan_text_paragraph_justifies_wrapped_lines_and_keeps_the_last_ragged() {
        let t = crate::text::TextType::default();
        let text = "a b c d e f g h i j k l";
        let width = crate::text::note_layout(&t, "a b c d ", true, &[]).width;
        let l = LabelLayout {
            name: None,
            own: None,
            size: LabelSize::Type,
            angle: None,
            wrap: Some(width),
            valign: VAlign::Top,
            spacing: vec![],
            runs: vec![],
            pens: vec![],
            paragraphs: vec![ParagraphLayout { align: Align::Justify, line_spacing: 1.6, indents: [1., 2., 1.], tabs: vec![] }],
        };
        let (block, _, _) = l.paragraph_layout(&t, text, Align::Left);
        assert!(block.lines.len() > 1);
        assert_eq!(block.lines[0].left, 1.);
        assert_eq!(block.lines[1].left, 2.);
        assert!((block.lines[0].width + 2. - block.width).abs() < 1e-6);
        assert!(block.lines.last().unwrap().width + 3. < block.width);
    }

    #[test]
    fn part_material_a_form_keeps_dynamic_colour_transparency_and_its_material_override() {
        let mut def: ObjectDefinition = serde_json::from_value(json!({
            "parameters":[{"name":"R","kind":"number","value":0.2,"instance":true},
                {"name":"Finish","kind":"material","value":"","instance":true}],
            "types":{"T":{}},
            "forms":[{"profile":[[0,0],[1,0],[1,1],[0,1]],"from":0,"to":2,"material":"Finish",
                "tint":{"rgb":["R",0.4,0.6],"transparency":0.25}}]
        }))
        .unwrap();
        def.rename_parameter("R", "Pigment");
        let def: ObjectDefinition = serde_json::from_value(serde_json::to_value(def).unwrap()).unwrap();
        let piece = |r: f64, material: &str| {
            let v = def.values("T", &BTreeMap::from([("Pigment".to_owned(), json!(r)), ("Finish".to_owned(), json!(material))])).unwrap();
            def.pieces(&v).unwrap().remove(0)
        };
        let (a, b) = (piece(0.2, ""), piece(0.8, ""));
        assert_eq!(a.tint, Some(Tint::Color([51, 102, 153], 25)));
        assert_eq!(b.tint, Some(Tint::Color([204, 102, 153], 25)));
        assert_eq!(a.tris, b.tris);
        assert_eq!(piece(0.8, "Oak").tint, None);
    }

    #[test]
    fn part_uv_conditional_projection_survives_rename_reopen_and_instance_edits() {
        let mut data = json!({
            "parameters":[{"name":"Pattern","kind":"yesno","value":false,"instance":true}],"types":{"T":{}},
            "forms":[{"profile":[[0,0],[120,0],[120,60],[0,60]],"from":0,"to":40,
                "texture_map":{"projection":"box","enabled":"Pattern","points":[[0,0,0],[1,0,0],[0,1,0],[0,0,1]]}}]
        });
        let mut def: ObjectDefinition = serde_json::from_value(data.clone()).unwrap();
        def.check(&|_| true).unwrap();
        def.rename_parameter("Pattern", "Grain");
        let saved = serde_json::to_value(&def).unwrap();
        assert_eq!(saved["forms"][0]["texture_map"]["enabled"], "Grain");
        let def: ObjectDefinition = serde_json::from_value(saved).unwrap();
        def.check(&|_| true).unwrap();
        let piece = |enabled| {
            let values = def.values("T", &BTreeMap::from([("Grain".into(), json!(enabled))])).unwrap();
            def.pieces(&values).unwrap().remove(0)
        };
        let (off, on) = (piece(false), piece(true));
        assert_eq!(off.tris, on.tris);
        assert!(off.texture_map.is_none());
        assert!(matches!(on.texture_map.as_deref(), Some(texture::Mapping::Axes { .. })));
        data["forms"][0]["texture_map"]["enabled"] = json!("Missing");
        let invalid: ObjectDefinition = serde_json::from_value(data).unwrap();
        assert!(invalid.check(&|_| true).is_err());
    }

    #[test]
    fn part_uv_edit_rename_reopen_and_copy_keep_axes_with_the_shape() {
        let mut f: ObjectDefinition = serde_json::from_value(json!({
            "parameters":[{"name":"Anchor","kind":"length","value":12,"instance":true}],"types":{"T":{}},
            "forms":[{"profile":[[0,0],[100,0],[100,50],[0,50]],"from":0,"to":40,"repeat":[[2,500,0,0]],
                "texture_map":{"projection":"box","points":[["Anchor",0,0],["Anchor+1",0,0],["Anchor",1,0],["Anchor",0,1]]}}]
        }))
        .unwrap();
        f.check(&|_| true).unwrap();
        f.rename_parameter("Anchor", "Shift");
        let saved = serde_json::to_value(&f).unwrap();
        assert_eq!(saved["forms"][0]["texture_map"]["points"][0][0], "Shift");
        let f: ObjectDefinition = serde_json::from_value(saved).unwrap();
        f.check(&|_| true).unwrap();
        for offset in [12., 20.] {
            let values = f.values("T", &BTreeMap::from([("Shift".into(), json!(offset))])).unwrap();
            let pieces = f.pieces(&values).unwrap();
            assert_eq!(pieces.len(), 2);
            for (p, x) in pieces.iter().zip([offset, offset + 500.]) {
                let Some(texture::Mapping::Axes { axes, .. }) = p.texture_map.as_deref() else { panic!("missing axes") };
                assert_eq!(axes[0], [x, 0., 0.]);
            }
        }
    }

    #[test]
    fn part_uv_shared_array_axes_survive_an_edit_and_reopen() {
        let map = json!({"projection":"box","points":[["Start",0,0],["Start+1",0,0],["Start",1,0],["Start",0,1]]});
        let mut panel = json!({"profile":[[0,0],[30,0],[30,20],[0,20]],"from":0,"to":10,"repeat":[[2,60,0,0]],"texture_map":map});
        let separate = panel.clone();
        panel["texture_map"]["shared"] = json!(true);
        let mut f: ObjectDefinition = serde_json::from_value(json!({
            "parameters":[{"name":"Start","kind":"length","value":10,"instance":true}],"types":{"T":{}},
            "forms":[panel,separate]
        }))
        .unwrap();
        f.check(&|_| true).unwrap();
        f.rename_parameter("Start", "Datum");
        let saved = serde_json::to_value(&f).unwrap();
        assert_eq!(saved["forms"][0]["texture_map"]["shared"], true);
        assert!(saved["forms"][1]["texture_map"].get("shared").is_none());
        let f: ObjectDefinition = serde_json::from_value(saved).unwrap();
        f.check(&|_| true).unwrap();
        for offset in [10., 35.] {
            let values = f.values("T", &BTreeMap::from([("Datum".into(), json!(offset))])).unwrap();
            let pieces = f.pieces(&values).unwrap();
            assert_eq!(pieces.len(), 4);
            for (p, x) in pieces.iter().zip([offset, offset, offset, offset + 60.]) {
                let Some(texture::Mapping::Axes { axes, .. }) = p.texture_map.as_deref() else { panic!("missing axes") };
                assert_eq!(axes[0], [x, 0., 0.]);
                assert_eq!(axes[1], [x + 1., 0., 0.]);
            }
            assert_eq!(pieces[1].tris, pieces[3].tris);
            assert_ne!(pieces[0].tris, pieces[1].tris);
        }
    }

    #[test]
    fn part_uv_explicit_coordinates_follow_a_triangulated_surface_and_reject_missing_vertices() {
        let mut data = json!({
            "types":{"T":{}},
            "forms":[{"polyhedron":{"points":[[0,0,0],[100,0,0],[100,100,0],[0,100,0]],"faces":[[[0,1,2,3]]]},
                "allow_surface":true,"texture_map":{"uv":[[0,0],[2,0],[2,1],[0,1]]}}]
        });
        let definition: ObjectDefinition = serde_json::from_value(data.clone()).unwrap();
        let pieces = definition.pieces(&Default::default()).unwrap();
        let piece = &pieces[0];
        let Some(texture::Mapping::Vertices { uv, .. }) = piece.texture_map.as_deref() else { panic!("missing vertex UV") };
        assert_eq!(uv.len(), 2);
        for (&[x, y, _], pair) in piece.tris.iter().flatten().zip(uv.iter().flatten()) {
            assert_eq!(*pair, [x / 50., y / 100.]);
        }
        data["forms"][0]["texture_map"]["uv"] = json!([[0, 0]]);
        let bad: ObjectDefinition = serde_json::from_value(data).unwrap();
        assert!(bad.check(&|_| true).is_err());
    }

    #[test]
    fn part_uv_seam_survives_holes_parameter_edits_serialization_and_mirroring() {
        let mut f: ObjectDefinition = serde_json::from_value(json!({
            "parameters":[{"name":"Bias","kind":"number","value":2,"instance":true}],"types":{"T":{}},
            "forms":[{"allow_surface":true,"transforms":[{"scale":{"axis":[1,0,0],"origin":[0,0,0],"by":-1}}],
                "polyhedron":{"points":[[0,0,0],[4,0,0],[4,4,0],[0,4,0],[1,1,0],[3,1,0],[3,3,0],[1,3,0],[-1,0,0]],
                    "faces":[[[0,1,2,3],[4,7,6,5]],[[0,3,8]]]},
                "texture_map":{"uv":[[0,0],[4,0],[4,4],[0,4],[1,1],[3,1],[3,3],[1,3],[-1,0],["Bias",0],["Bias",4]],
                    "corner_indices":[0,1,2,3,4,7,6,5,9,10,8]}}]
        }))
        .unwrap();
        f.check(&|_| true).unwrap();
        f.rename_parameter("Bias", "Shift");
        let saved = serde_json::to_value(f).unwrap();
        assert_eq!(saved["forms"][0]["texture_map"]["uv"][9][0], "Shift");
        let f: ObjectDefinition = serde_json::from_value(saved).unwrap();
        f.check(&|_| true).unwrap();
        for offset in [2., 5.] {
            let values = f.values("T", &BTreeMap::from([("Shift".into(), json!(offset))])).unwrap();
            let pieces = f.pieces(&values).unwrap();
            let piece = &pieces[0];
            let Some(texture::Mapping::Vertices { uv, reversed }) = piece.texture_map.as_deref() else { panic!("missing UV") };
            assert!(*reversed);
            assert_eq!(uv.len(), 9);
            assert_eq!(piece.tris.len(), uv.len());
            for (i, (tri, mut pairs)) in piece.tris.iter().zip(uv.iter().copied()).enumerate() {
                pairs.swap(1, 2);
                for (&[x, y, _], p) in tri.iter().zip(pairs) {
                    let u = if i == 8 && x == 0. { offset } else { -x };
                    assert_eq!(p, [u, y]);
                }
            }
        }
    }

    #[test]
    fn part_uv_seam_follows_a_solids_outward_winding_and_rejects_bad_indices() {
        let mut data = json!({
            "types":{"T":{}},
            "forms":[{"polyhedron":{"points":[[0,0,0],[1,0,0],[0,1,0],[0,0,1]],"faces":[[[0,1,2]],[[0,3,1]],[[0,2,3]],[[1,3,2]]]},
                "texture_map":{"uv":[[0,0],[1,0],[0,1],[0,2]],"corner_indices":[0,1,2,0,3,1,0,2,3,1,3,2]}}]
        });
        let f: ObjectDefinition = serde_json::from_value(data.clone()).unwrap();
        f.check(&|_| true).unwrap();
        let pieces = f.pieces(&Default::default()).unwrap();
        let piece = &pieces[0];
        let Some(texture::Mapping::Vertices { uv, reversed }) = piece.texture_map.as_deref() else { panic!("missing UV") };
        assert!(!*reversed);
        assert_eq!(uv.len(), 4);
        for (&[x, y, z], pair) in piece.tris.iter().flatten().zip(uv.iter().flatten()) {
            assert_eq!(*pair, [x, y + z * 2.]);
        }
        for ids in
            [json!([]), json!([0, 1, 2]), json!([0, 1, 2, 0, 3, 1, 0, 2, 3, 1, 3, 4]), json!([0, 1, 2, 0, 3, 1, 0, 2, 3, 1, 3, 2, 0])]
        {
            data["forms"][0]["texture_map"]["corner_indices"] = ids;
            let bad: ObjectDefinition = serde_json::from_value(data.clone()).unwrap();
            assert!(bad.check(&|_| true).is_err());
            assert!(bad.pieces(&Default::default()).is_err());
        }
    }

    #[test]
    fn part_shadow_formulas_survive_rename_and_serialization_and_do_not_change_shape() {
        let mut definition: ObjectDefinition = serde_json::from_value(json!({
            "parameters":[{"name":"Flag","kind":"yesno","value":false,"instance":true}],
            "types":{"T":{}},
            "forms":[{"profile":[[0,0],[100,0],[100,50],[0,50]],"from":0,"to":40,
                "shadow":{"cast_formula":"if(Flag,2,1)","receive_formula":"Flag"}}]
        }))
        .unwrap();
        definition.rename_parameter("Flag", "West");
        let stored = serde_json::to_string(&definition).unwrap();
        let def: ObjectDefinition = serde_json::from_str(&stored).unwrap();
        let piece = |flag| {
            let values = def.values("T", &BTreeMap::from([("West".to_owned(), json!(flag))])).unwrap();
            def.pieces(&values).unwrap().remove(0)
        };
        let (a, b) = (piece(false), piece(true));
        assert_eq!(a.shadow.cast, visibility::ShadowCast::On);
        assert!(!a.shadow.receive);
        assert_eq!(b.shadow.cast, visibility::ShadowCast::Off);
        assert!(b.shadow.receive);
        assert_eq!(a.tris, b.tris);
        assert_eq!(a.material, b.material);
    }

    #[test]
    fn plan_text_style_can_change_per_instance_without_modifying_the_type() {
        let mut f: ObjectDefinition = serde_json::from_value(json!({
            "parameters":[{"name":"Flag","kind":"yesno","value":false,"instance":true}],
            "types":{"T":{}},
            "symbols":[{"text":{"at":[0,0],"height":2.5,"text_type":"Title","value":"Вход",
                "overrides":{"bold":"Flag","anchor":"1+8*Flag","width_factor":"1+0.2*Flag"}}}],
            "text_types":{"Title":{"font":"Arial","size":2.5}}
        }))
        .unwrap();
        f.rename_parameter("Flag", "Show");
        for flag in [true, false] {
            let vals = f.values("T", &BTreeMap::from([("Show".to_owned(), json!(flag))])).unwrap();
            let Mark::Label { align, layout, .. } = &f.marks(&vals).unwrap()[0] else { panic!() };
            let t = layout.own.as_ref().unwrap();
            assert_eq!(t.bold, flag);
            assert_eq!(t.width_factor, if flag { 1.2 } else { 1. });
            assert_eq!((*align, layout.valign), if flag { (Align::Right, VAlign::Bottom) } else { (Align::Left, VAlign::Top) });
            assert!(!f.text_types["Title"].bold);
        }
    }

    #[test]
    fn plan_text_preserves_rich_spans_when_fields_change_length() {
        let mut f: ObjectDefinition = serde_json::from_value(json!({
            "parameters":[{"name":"N","kind":"number","value":2,"instance":true}],
            "types":{"T":{}},
            "symbols":[{"text":{"at":[0,0],"height":2.5,"text_type":"Title",
                "value":"{N} шт. {N}","runs":[{"from":4,"to":7,"italic":true},{"from":8,"to":11,"bold":true}]}}],
            "text_types":{"Title":{"font":"Arial","size":2.5}}
        }))
        .unwrap();
        f.rename_parameter("N", "Count");
        let vals = f.values("T", &BTreeMap::from([("Count".to_owned(), json!(1234))])).unwrap();
        let Mark::Label { text, layout, .. } = &f.marks(&vals).unwrap()[0] else { panic!() };
        assert_eq!(text, "1234 шт. 1234");
        assert_eq!(layout.runs.iter().map(|r| (r.from, r.to)).collect::<Vec<_>>(), [(5, 8), (9, 13)]);
    }

    #[test]
    fn plan_text_formats_numbers_after_a_change_and_rename() {
        let mut f: ObjectDefinition = serde_json::from_value(json!({
            "parameters":[{"name":"Length","kind":"number","value":0.012,"instance":true}],
            "types":{"T":{}},
            "symbols":[{"text":{"at":[10,20],"height":2.5,"text_type":"Title",
                "value":"X {Length:%6.1mm} / {Length:%.3m}", "angle":30,"valign":"top"}}],
            "text_types":{"Title":{"font":"Arial","size":2.5,"bold":true}}
        }))
        .unwrap();
        let shown = |f: &ObjectDefinition, set| {
            let values = f.values("T", &set).unwrap();
            let Mark::Label { text, .. } = &f.marks(&values).unwrap()[0] else { panic!() };
            text.clone()
        };
        assert_eq!(shown(&f, BTreeMap::new()), "X   12.0 / 0.012");
        f.rename_parameter("Length", "Span");
        assert_eq!(shown(&f, BTreeMap::from([("Span".to_owned(), json!(0.02))])), "X   20.0 / 0.020");
        assert!(label_parameters("{Span:%999999.0mm}").is_err());
    }

    /// Each symbol alone, as a plan draws it (what a front end boxes and lights it by): its mark sized by the values, none where
    /// its Visible or its Visibility Settings leave it out, or past the end of the list; the marks of all are those of each.
    #[test]
    fn object_capacity_compact_fill_keeps_each_hole_in_one_region() {
        let square = |x: i32, y: i32, d: i32| [[x, y], [x + d, y], [x + d, y + d], [x, y + d]];
        let mut rings = vec![square(0, 0, 190)];
        for i in 0..19 {
            for j in 0..19 {
                rings.push(square(10 * i + 2, 10 * j + 2, 6));
            }
        }
        let object: ObjectDefinition = serde_json::from_value(json!({
            "parameters":[], "types":{"T":{}}, "symbols":[{"fill":{"rings":rings,"ground":-1}}]
        }))
        .unwrap();
        let values = object.values("T", &BTreeMap::new()).unwrap();
        let marks = object.marks(&values).unwrap();
        let [Mark::Fill { rings, .. }] = marks.as_slice() else { panic!() };
        let before = crate::sketch::SPENT.with(std::cell::Cell::get);
        let regions = mask_regions(rings);
        let steps = crate::sketch::SPENT.with(std::cell::Cell::get) - before;
        assert!(steps < 100_000, "{steps} steps for disjoint holes");
        assert_eq!(regions.len(), 1);
        assert_eq!(regions[0].holes.len(), 361);
        assert_eq!(regions[0].area(), 190. * 190. - 361. * 36.);
    }

    #[test]
    fn object_capacity_compact_fill_counts_circles_and_checks_hidden_boundaries() {
        // Hidden: the capacity checks apply before evaluation or intersection tests.
        let accepts = |count, corners, circles| {
            let f: ObjectDefinition = serde_json::from_value(json!({
                "parameters":[], "types":{"T":{}}, "symbols":[{"visible":0,"fill":{
                    "rings":vec![vec![[0,0]; corners]; count],
                    "circles":vec![json!({"centre":[1,1],"radius":1}); circles]
                }}]
            }))
            .unwrap();
            let values = f.values("T", &BTreeMap::new()).unwrap();
            f.marks(&values).is_ok()
        };
        assert!(accepts(512, 8, 0));
        assert!(!accepts(513, 3, 0));
        assert!(accepts(509, 8, 1));
        assert!(!accepts(510, 8, 1));
        assert!(accepts(256, 17, 0));
        assert!(!accepts(257, 17, 0));
        assert!(!accepts(1, MAX_LOOP_POINTS + 1, 0));
    }

    #[test]
    fn plan_points_keep_conditional_ids_and_validate_inactive_coordinates_after_reopening() {
        let mut f: ObjectDefinition = serde_json::from_value(json!({
            "parameters":[{"name":"Extra","kind":"yesno","value":false,"instance":true}],"types":{"T":{}},
            "symbols":[{"line":[[0,0],[100,0]]}],
            "plan_points":[{"at":[10,20],"source_id":7,"visible":"(Extra)=(1)"},{"at":[90,15],"source_id":8}]
        }))
        .unwrap();
        f.check(&|_| true).unwrap();
        f.rename_parameter("Extra", "More");
        let mut f: ObjectDefinition = serde_json::from_value(serde_json::to_value(f).unwrap()).unwrap();
        f.check(&|_| true).unwrap();
        let off = f.values("T", &BTreeMap::new()).unwrap();
        let on = f.values("T", &BTreeMap::from([("More".into(), json!(true))])).unwrap();
        let fixed = PlanSnap { at: P2(90., 15.), source_id: Some(8) };
        assert_eq!(f.snap_points(&off).unwrap(), [fixed]);
        assert_eq!(f.snap_points(&on).unwrap(), [PlanSnap { at: P2(10., 20.), source_id: Some(7) }, fixed]);
        assert_eq!(f.plan_points[0].source_id, Some(7));
        f.plan_points[0].at[0] = Expr::Formula("1 / 0".into());
        assert!(f.check(&|_| true).unwrap_err().contains("plan point 1"));
        f.plan_points[0].at[0] = Expr::Formula("10".into());
        f.plan_points[0].visible = Some(Expr::Formula("Absent".into()));
        assert!(f.check(&|_| true).is_err());
    }

    #[test]
    fn plan_points_validate_ids_and_coordinates_and_rename_their_inputs() {
        let mut f: ObjectDefinition = serde_json::from_value(json!({
            "parameters":[{"name":"Span","value":70,"instance":true}],"types":{"T":{}},
            "symbols":[{"line":[[0,0],[100,0]]}],
            "plan_points":[{"at":["Span / 2",5],"source_id":17}]
        }))
        .unwrap();
        f.check(&|_| true).unwrap();
        f.rename_parameter("Span", "Length");
        let v = f.values("T", &BTreeMap::from([("Length".into(), json!(350))])).unwrap();
        assert_eq!(f.snap_points(&v).unwrap(), [PlanSnap { at: P2(175., 5.), source_id: Some(17) }]);
        assert_eq!(f.marks(&v).unwrap().len(), 1);
        let mut f: ObjectDefinition = serde_json::from_value(serde_json::to_value(f).unwrap()).unwrap();
        assert_eq!(f.plan_points[0].source_id, Some(17));
        f.plan_points.push(f.plan_points[0].clone());
        assert!(f.check(&|_| true).unwrap_err().contains("plan point ID"));
        f.plan_points[1].source_id = None;
        f.plan_points[1].at[0] = Expr::Formula("1 / 0".into());
        assert!(f.check(&|_| true).unwrap_err().contains("plan point 2"));
    }

    #[test]
    fn object_capacity_bounds_a_path_separately_from_a_triangulated_face() {
        let line: Vec<_> = (0..MAX_LINE_POINTS).map(|i| json!([i, 0])).collect();
        let mut f: ObjectDefinition = serde_json::from_value(json!({
            "parameters":[], "types":{"T":{}}, "symbols":[{"line":line}]
        }))
        .unwrap();
        let v = f.values("T", &BTreeMap::new()).unwrap();
        assert_eq!(f.marks(&v).unwrap()[0].points().len(), MAX_LINE_POINTS);
        f.symbols[0].line.push([Expr::Number(MAX_LINE_POINTS as f64), Expr::Number(0.)]);
        assert!(f.marks(&v).unwrap_err().contains(&format!("{MAX_LINE_POINTS} points")));
    }

    #[test]
    fn a_symbol_alone_is_the_mark_the_plan_draws_it_with() {
        use crate::graphics::Detail;
        let f: ObjectDefinition = serde_json::from_value(json!({
            "parameters": [{"name": "Width", "value": 600}],
            "types": {"T": {}},
            "symbols": [{"line": [[0, 0], ["Width", 0]]}, {"dot": {"centre": [0, 100], "radius": 20}, "visible": 0},
                        {"text": {"at": [0, -200], "height": 100, "value": "A"}, "visibility": {"coarse": true, "medium": false, "fine": false}}],
        }))
        .unwrap();
        let values = f.values("T", &BTreeMap::new()).unwrap();
        assert_eq!(f.symbol_mark(0, &values, None).unwrap(), Some(Mark::Line(vec![P2(0.0, 0.0), P2(600.0, 0.0)])));
        assert_eq!(f.symbol_mark(1, &values, None).unwrap(), None, "hidden by its Visible");
        assert!(matches!(f.symbol_mark(2, &values, Some(Detail::Coarse)).unwrap(), Some(Mark::Label { .. })));
        assert_eq!(f.symbol_mark(2, &values, Some(Detail::Fine)).unwrap(), None, "left out at Fine");
        assert_eq!(f.symbol_mark(3, &values, None).unwrap(), None, "no fourth");
        let each: Vec<Mark> = (0..3).filter_map(|i| f.symbol_mark(i, &values, Some(Detail::Coarse)).unwrap()).collect();
        let all: Vec<Mark> = f.marks_in(&values, Detail::Coarse).unwrap().into_iter().map(|(m, ..)| m).collect();
        assert_eq!(each, all);
    }

    fn table() -> ObjectDefinition {
        serde_json::from_value(json!({
            "parameters": [
                {"name": "Width", "value": 1000},
                {"name": "Depth", "value": 600},
                {"name": "Height", "instance": true, "value": 750},
                {"name": "Top", "formula": "Height - 30"},
                {"name": "Area", "kind": "number", "formula": "Width * Depth / 1e6"},
                {"name": "Legs", "kind": "yesno", "value": true},
                {"name": "Finish", "kind": "material", "value": "Timber"}
            ],
            "types": {"1000 x 600": {}, "Small": {"Width": 800}},
            "forms": [
                {"profile": [[0, 0], ["Width", 0], ["Width", "Depth"], [0, "Depth"]], "from": "Top", "to": "Height", "material": "Finish"},
                {"profile": [[0, 0], [50, 0], [50, 50], [0, 50]], "from": 0, "to": "Top", "visible": "Legs"}
            ]
        }))
        .unwrap()
    }

    #[test]
    fn types_and_components_set_parameters_and_formulas_follow() {
        let f = table();
        let v = f.values("Small", &BTreeMap::from([("Height".to_string(), json!(700))])).unwrap();
        let n = |k: &str| match v.get(k) {
            Some(Val::Number(x)) => *x,
            other => panic!("{k}: {other:?}"),
        };
        assert_eq!([n("Width"), n("Depth"), n("Height"), n("Top"), n("Area"), n("Legs")], [800.0, 600.0, 700.0, 670.0, 0.48, 1.0]);
        assert_eq!(v.get("Finish"), Some(&Val::Text("Timber".into())));
        let mut cyclic = f.clone();
        cyclic.parameters[0].formula = Some("Depth + Top".into());
        cyclic.parameters[1].formula = Some("Width - 1".into());
        let e = cyclic.values("Small", &BTreeMap::new()).unwrap_err();
        assert!(e.contains("Width") && e.contains("itself"), "{e}");
        assert!(f.values("Huge", &BTreeMap::new()).unwrap_err().contains("Huge"));
    }

    #[test]
    fn long_formulas_and_long_chains_of_them_never_exhaust_the_stack() {
        // A flat sum of many terms reads; parameters each taking the next, deeper than any object
        // needs, are refused, and neither runs a small stack dry.
        let worked = std::thread::Builder::new()
            .stack_size(256 * 1024)
            .spawn(|| {
                let flat = format!("1{}", " + 1".repeat(600));
                let sum = eval(&flat, &mut |_| Ok(0.0));
                let terms = format!("P{{}}{}", " + 1".repeat(500));
                let parameters: Vec<Value> = (0..64)
                    .map(|i| {
                        if i == 63 {
                            json!({"name": "P63", "value": 1})
                        } else {
                            json!({"name": format!("P{i}"), "formula": terms.replace("{}", &(i + 1).to_string())})
                        }
                    })
                    .collect();
                let f: ObjectDefinition = serde_json::from_value(json!({"parameters": parameters, "types": {"A": {}}})).unwrap();
                (sum, f.values("A", &BTreeMap::new()))
            })
            .unwrap()
            .join()
            .unwrap();
        assert_eq!(worked.0, Ok(601.0));
        assert!(worked.1.unwrap_err().contains("deep"));
    }

    #[test]
    fn an_object_too_big_to_build_is_refused() {
        let ring = |n: usize| -> Vec<Value> {
            (0..n).map(|k| (k as f64 * std::f64::consts::TAU / n as f64).sin_cos()).map(|(s, c)| json!([100.0 * c, 100.0 * s])).collect()
        };
        let f: ObjectDefinition =
            serde_json::from_value(json!({"types": {"A": {}}, "forms": [{"profile": ring(sketch::MAX_SKETCH + 1), "to": 10}]})).unwrap();
        assert!(f.check(&|_| true).unwrap_err().contains("more than"));
        // Many types, each building a little: past what one object may build, refused.
        let types: serde_json::Map<String, Value> = (0..MAX_TYPES).map(|k| (format!("T{k}"), json!({}))).collect();
        let form = json!({"profile": ring(MAX_PROFILE), "to": 10});
        let f: ObjectDefinition = serde_json::from_value(json!({"types": types, "forms": [form, form]})).unwrap();
        assert!(f.check(&|_| true).unwrap_err().contains("triangles"));
    }

    /// A closed surface's volume: the triangles' signed tetrahedra from the origin, positive while
    /// they face out.
    fn volume(tris: &[[P3; 3]]) -> f64 {
        tris.iter().map(|[a, b, c]| crate::view3d::dot(*a, crate::view3d::cross(*b, *c)) / 6.0).sum::<f64>()
    }

    #[test]
    fn forms_sweep_their_profiles_across_their_planes() {
        let f = table();
        let v = f.values("1000 x 600", &BTreeMap::new()).unwrap();
        let pieces = f.pieces(&v).unwrap();
        assert_eq!(pieces.len(), 2);
        let top = &pieces[0];
        assert_eq!((top.bottom, top.top, top.material.as_str(), top.round), (720.0, 750.0, "Timber", false));
        assert!((volume(&top.tris) - 1000.0 * 600.0 * 30.0).abs() < 1e-3, "{}", volume(&top.tris));
        assert_eq!(top.outline, [P2(0.0, 0.0), P2(1000.0, 0.0), P2(1000.0, 600.0), P2(0.0, 600.0)]);
        // Hidden: no leg.
        let mut no_legs = v.clone();
        no_legs.insert("Legs".into(), Val::Number(0.0));
        assert_eq!(f.pieces(&no_legs).unwrap().len(), 1);
        // Upright profiles: a back across x and z, swept along y; a rail across y and z, along x;
        // a round post, its sides one surface.
        let f: ObjectDefinition = serde_json::from_value(json!({
            "types": {"A": {}},
            "forms": [
                {"plane": "xz", "profile": [[0, 400], [500, 400], [500, 900], [0, 900]], "from": 0, "to": 40},
                {"plane": "yz", "profile": [[0, 0], [300, 0], [300, 100]], "from": 10, "to": 210},
                {"circle": {"centre": [100, 100], "radius": 20}, "from": 0, "to": 1000}
            ]
        }))
        .unwrap();
        let pieces = f.pieces(&f.values("A", &BTreeMap::new()).unwrap()).unwrap();
        let back = &pieces[0];
        assert!((volume(&back.tris) - 500.0 * 500.0 * 40.0).abs() < 1e-3);
        assert_eq!((back.bottom, back.top), (400.0, 900.0));
        assert_eq!(back.outline, [P2(0.0, 0.0), P2(500.0, 0.0), P2(500.0, 40.0), P2(0.0, 40.0)]);
        let rail = &pieces[1];
        assert!((volume(&rail.tris) - 300.0 * 100.0 / 2.0 * 200.0).abs() < 1e-3);
        assert_eq!(rail.outline, [P2(10.0, 0.0), P2(210.0, 0.0), P2(210.0, 300.0), P2(10.0, 300.0)]);
        let post = &pieces[2];
        let ring = crate::geom::area(&post.outline);
        assert!(
            post.round && (volume(&post.tris) - ring * 1000.0).abs() < 1e-3 && (ring / (std::f64::consts::PI * 400.0) - 1.0).abs() < 0.01
        );
        // Nothing to sweep, or a profile with no area: said.
        let mut flat = table();
        flat.forms[0].to = Expr::Formula("Top".into());
        assert!(flat.pieces(&flat.values("Small", &BTreeMap::new()).unwrap()).unwrap_err().contains("form 1"));
    }

    /// The pieces of an object of `forms`, its one type built.
    fn built(forms: Value) -> Result<Vec<Piece>, String> {
        let f: ObjectDefinition =
            serde_json::from_value(json!({"types": {"A": {}}, "parameters": [{"name": "R", "value": 300}], "forms": forms}))
                .map_err(|e| e.to_string())?;
        f.check(&|_| true)?;
        f.pieces(&f.values("A", &BTreeMap::new())?)
    }

    #[test]
    fn form_arrays_follow_local_dimensions_and_later_voids_reach_the_copies() {
        let mut base = json!({"profile":[[0,0],[40,0],[40,20],[0,20]],"from":0,"to":10,
            "repeat":[[3,"R",0,10],[2,0,-50,0]]});
        let pieces = built(json!([base])).unwrap();
        assert_eq!(pieces.len(), 6);
        assert_eq!((pieces[5].bottom, pieces[5].top), (20., 30.));
        assert!(pieces[5].outline.contains(&P2(600., -50.)));
        let cut = json!({"profile":[[599,-51],[641,-51],[641,-29],[599,-29]],"from":19,"to":31,"void":true});
        assert_eq!(built(json!([base, cut])).unwrap().len(), 5);
        for bad in [json!([[0, 1, 1, 1]]), json!([[2, 0, 0, 0]]), json!([[200, 0, 0, 10], [200, 0, 10, 0]])] {
            base["repeat"] = bad;
            assert!(built(json!([base])).is_err());
        }
    }

    #[test]
    fn mesh_axes_follow_type_values_and_reflections_preserve_winding() {
        let surface = json!([[[0, 0, 0], [1, 0, 0], [0, 2, 1]]]);
        let pieces = built(json!([{"mesh":surface, "allow_surface":true, "mesh_transform":[["-R",5,2],[8,7,"R / 2"]]}])).unwrap();
        assert!(pieces[0].surface);
        assert!(built(json!([{"mesh":surface, "allow_surface":true, "void":true}])).is_err());
        assert_eq!(pieces[0].tris, [[[8., 7., 150.], [8., 17., 152.], [-292., 7., 150.]]]);
        assert_eq!((pieces[0].bottom, pieces[0].top), (150., 152.));
        assert!(built(json!([{"mesh":surface, "mesh_transform":[[1,0,1],[0,0,0]]}])).is_err());
        let raised = built(json!([{"mesh":surface, "mesh_lift":[0,"R"], "mesh_transform":[[1,1,2],[0,0,10]]}])).unwrap();
        assert_eq!((raised[0].bottom, raised[0].top), (10., 612.));
        assert!(built(json!([{"mesh":surface, "mesh_lift":[0,-1]}])).is_err());
    }

    #[test]
    fn swept_surfaces_keep_only_the_selected_end_faces_and_cannot_cut() {
        let mut tube = json!({
            "sketch":[{"start":[0,0],"end":[100,0]}],
            "sweep":{"profile":[{"centre":[0,50],"radius":10}]}
        });
        let solid = built(json!([tube])).unwrap().remove(0);
        assert!(!solid.surface);
        let caps = |p: &Piece| [0., 100.].map(|x| p.tris.iter().any(|t| t.iter().all(|q| q[0] == x)));
        assert_eq!(caps(&solid), [true, true]);
        for (ends, expected) in [("start", [true, false]), ("end", [false, true]), ("neither", [false, false])] {
            tube["sweep"]["caps"] = json!(ends);
            let part = built(json!([tube])).unwrap().remove(0);
            assert!(part.surface);
            assert_eq!(caps(&part), expected);
        }
        tube["void"] = json!(true);
        assert!(built(json!([tube])).unwrap_err().contains("open sweep"));
    }

    #[test]
    fn a_revolve_turns_its_profile_about_its_axis() {
        // A tube: a rectangle across x and z, 100 to `R` out from the z axis, turned all the way round it.
        let ring = json!([[100, 0], ["R", 0], ["R", 500], [100, 500]]);
        let tube = built(json!([{"plane": "xz", "profile": ring, "axis": [[0, 0], [0, 1]], "to": 360}])).unwrap();
        let [p] = tube.as_slice() else { panic!("{tube:?}") };
        // Its sides are polygons of 32 sides: their area is a hair under the circle's.
        let k = 16.0 * (std::f64::consts::TAU / 32.0).sin() / std::f64::consts::PI;
        let want = std::f64::consts::PI * (300.0 * 300.0 - 100.0 * 100.0) * 500.0 * k;
        assert!((volume(&p.tris) / want - 1.0).abs() < 1e-6, "{} not {want}", volume(&p.tris));
        assert_eq!((p.bottom, p.top), (0.0, 500.0));
        assert!(
            (crate::geom::area(&p.outline) / (std::f64::consts::PI * 300.0 * 300.0 * k) - 1.0).abs() < 1e-6,
            "seen from above, its rim"
        );
        // A quarter of it, closed at both ends; its axis given the other way round, or across x and y.
        let quarter = built(json!([{"plane": "xz", "profile": ring, "axis": [[0, 1], [0, 0]], "from": 0, "to": 90}])).unwrap();
        assert!((volume(&quarter[0].tris) / (want / 4.0) - 1.0).abs() < 1e-6, "{}", volume(&quarter[0].tris));
        let half = built(json!([{"profile": [[100, 0], [300, 0], [300, 50], [100, 50]], "axis": [[0, 0], [0, 1]], "to": 180}])).unwrap();
        let ring_of = std::f64::consts::PI * (300.0 * 300.0 - 100.0 * 100.0) * 50.0 * k;
        assert!((volume(&half[0].tris) / (ring_of / 2.0) - 1.0).abs() < 1e-6, "{}", volume(&half[0].tris));
        assert!((half[0].top - half[0].bottom - 300.0).abs() < 1e-6, "turned out of its plane, 300 to one side");
        // A profile across its axis, an axis of one point, a turn of nothing or more than all the way: said.
        for (form, says) in [
            (json!({"plane": "xz", "profile": [[-100, 0], [300, 0], [300, 500]], "axis": [[0, 0], [0, 1]], "to": 360}), "crosses its axis"),
            (json!({"plane": "xz", "profile": ring, "axis": [[0, 0], [0, 0]], "to": 360}), "axis"),
            (json!({"plane": "xz", "profile": ring, "axis": [[0, 0], [0, 1]], "from": 90, "to": 90}), "nothing"),
            (json!({"plane": "xz", "profile": ring, "axis": [[0, 0], [0, 1]], "to": 400}), "360"),
        ] {
            let e = built(json!([form])).unwrap_err();
            assert!(e.contains(says) && e.contains("form 1"), "{e}");
        }
    }

    #[test]
    fn a_revolve_faces_out_whatever_plane_side_and_direction_it_turns() {
        // The same tube, 100 to 300 out and 500 along: drawn across each plane, to either side of its axis, the axis given
        // either way round, from any angle: one volume, turned out.
        let k = 16.0 * (std::f64::consts::TAU / 32.0).sin();
        let want = k * (300.0 * 300.0 - 100.0 * 100.0) * 500.0;
        let across = |a0: f64, a1: f64| json!([[a0, 0], [a1, 0], [a1, 500], [a0, 500]]);
        for (plane, profile, axis) in [
            ("xz", across(100.0, 300.0), json!([[0, 0], [0, 1]])),
            ("xz", across(100.0, 300.0), json!([[0, 1], [0, 0]])),
            ("xz", across(-300.0, -100.0), json!([[0, 0], [0, 1]])),
            ("xz", across(-300.0, -100.0), json!([[0, 1], [0, 0]])),
            ("yz", across(100.0, 300.0), json!([[0, 0], [0, 1]])),
            ("yz", across(-300.0, -100.0), json!([[0, 1], [0, 0]])),
            ("xy", json!([[0, 100], [500, 100], [500, 300], [0, 300]]), json!([[0, 0], [1, 0]])),
            ("xy", json!([[0, -300], [500, -300], [500, -100], [0, -100]]), json!([[1, 0], [0, 0]])),
            ("xy", json!([[0, 100], [500, 100], [500, 300], [0, 300]]), json!([[0, 0], [1, 0]])),
        ] {
            for (from, to) in [(0, 360), (-90, 270), (30, 390)] {
                let tube = built(json!([{"plane": plane, "profile": profile, "axis": axis, "from": from, "to": to}]));
                let tube = tube.unwrap_or_else(|e| panic!("{plane} {profile} {axis}: {e}"));
                let v = volume(&tube[0].tris);
                assert!((v / want - 1.0).abs() < 1e-6, "{plane} {profile} {axis} {from} to {to}: {v} not {want}");
            }
        }
        // A part turn is closed by two caps, turned out. About an axis beside the origin, with neither cap in a plane through it
        // (a cap in one adds nothing to the volume, however it faces), the volume is the sector's only if both are.
        let sector = k / 4.0 * (300.0 * 300.0 - 100.0 * 100.0) * 500.0;
        for (from, to) in [(30, 120), (-120, -30)] {
            for axis in [json!([[1000, 0], [1000, 1]]), json!([[1000, 1], [1000, 0]])] {
                let part =
                    built(json!([{"plane": "xz", "profile": across(1100.0, 1300.0), "axis": axis, "from": from, "to": to}])).unwrap();
                let v = volume(&part[0].tris);
                assert!((v / sector - 1.0).abs() < 1e-6, "{axis} {from} to {to}: {v} not {sector}");
            }
        }
    }

    #[test]
    fn a_part_turn_about_an_upright_axis_shows_a_slice_in_plan_and_a_circle_makes_a_torus() {
        let k = 16.0 * (std::f64::consts::TAU / 32.0).sin();
        let ring = json!([[100, 0], [300, 0], [300, 500], [100, 500]]);
        let quarter = built(json!([{"plane": "xz", "profile": ring, "axis": [[0, 0], [0, 1]], "to": 90}])).unwrap();
        let outline = &quarter[0].outline;
        // 4 sin δ (R² − r²) where δ is a step's angle: a quarter of the ring, as the polygon makes it, counter-clockwise, from +x.
        assert!((crate::geom::area(outline) / (k / 4.0 * (300.0 * 300.0 - 100.0 * 100.0)) - 1.0).abs() < 1e-6, "{outline:?}");
        assert!(outline.iter().all(|p| p.0 > -1e-6 && p.1 > -1e-6), "in the first quarter: {outline:?}");
        // The same turned the other way round the axis, the other way round the plan.
        let down = built(json!([{"plane": "xz", "profile": ring, "axis": [[0, 1], [0, 0]], "to": 90}])).unwrap();
        assert!(down[0].outline.iter().all(|p| p.0 > -1e-6 && p.1 < 1e-6), "{:?}", down[0].outline);
        // A profile on the axis: a slice of a disc, its centre one of its corners.
        let wedge =
            built(json!([{"plane": "xz", "profile": [[0, 0], [300, 0], [300, 500], [0, 500]], "axis": [[0, 0], [0, 1]], "to": 90}]));
        assert!((crate::geom::area(&wedge.unwrap()[0].outline) / (k / 4.0 * 300.0 * 300.0) - 1.0).abs() < 1e-6);
        // A circle turned about an axis beside it: a torus. Its volume is its circle's area times the way its centre goes.
        let donut = built(json!([{"plane": "xz", "circle": {"centre": [500, 100], "radius": 100}, "axis": [[0, 0], [0, 1]], "to": 360}]));
        let donut = donut.unwrap();
        let (v, exact) = (volume(&donut[0].tris), 2.0 * std::f64::consts::PI.powi(2) * 500.0 * 100.0 * 100.0);
        assert!((v / exact - 1.0).abs() < 0.03, "{v} not about {exact}");
        assert_eq!((donut[0].bottom, donut[0].top), (0.0, 200.0), "its circle's lowest and highest");
        // A mesh has no axis to turn about, and a form of more than one kind is still refused.
        let f: ObjectDefinition = serde_json::from_value(
            json!({"types": {"A": {}}, "forms": [{"mesh": [[[0, 0, 0], [1, 0, 0], [0, 1, 0]]], "axis": [[0, 0], [0, 1]]}]}),
        )
        .unwrap();
        assert!(f.check(&|_| true).unwrap_err().contains("axis"));
    }

    #[test]
    fn a_void_cuts_the_forms_it_passes_through_and_shows_nothing_itself() {
        let slab = json!({"profile": [[0, 0], [1000, 0], [1000, 1000], [0, 1000]], "from": 0, "to": 100});
        let hole = |shown: Value| json!({"profile": [[400, 400], [600, 400], [600, 600], [400, 600]], "from": -10, "to": 110, "void": true, "visible": shown});
        let cut = built(json!([slab, hole(json!(1))])).unwrap();
        let [p] = cut.as_slice() else { panic!("{cut:?}") };
        assert!((volume(&p.tris) - (1000.0 * 1000.0 - 200.0 * 200.0) * 100.0).abs() < 1e-3, "{}", volume(&p.tris));
        // Hidden, it cuts nothing; away from the slab, nothing is cut.
        assert!((volume(&built(json!([slab, hole(json!(0))])).unwrap()[0].tris) - 1e8).abs() < 1e-3);
        let away = json!({"profile": [[2000, 0], [2100, 0], [2100, 100], [2000, 100]], "to": 100, "void": true});
        assert!((volume(&built(json!([slab, away])).unwrap()[0].tris) - 1e8).abs() < 1e-3);
        // A void cuts what's listed before it: a form after it is whole, as a pane in the hole of a sash.
        let pane = json!({"profile": [[450, 450], [550, 450], [550, 550], [450, 550]], "from": 0, "to": 100});
        let both = built(json!([slab, hole(json!(1)), pane])).unwrap();
        assert_eq!(both.len(), 2);
        assert!((volume(&both[0].tris) - 9.6e7).abs() < 1e-3 && (volume(&both[1].tris) - 100.0 * 100.0 * 100.0).abs() < 1e-3);
        // A round bowl out of a block, as a basin's: what's left is the block less the bowl.
        let block = json!({"profile": [[-300, -300], [300, -300], [300, 300], [-300, 300]], "from": 0, "to": 200});
        let bowl = json!({"plane": "xz", "profile": [[0, 50], [200, 50], [200, 250], [0, 250]], "axis": [[0, 0], [0, 1]], "to": 360, "void": true});
        let basin = built(json!([block, bowl])).unwrap();
        let k = 16.0 * (std::f64::consts::TAU / 32.0).sin();
        assert!((volume(&basin[0].tris) - (600.0 * 600.0 * 200.0 - k * 200.0 * 200.0 * 150.0)).abs() < 1.0, "{}", volume(&basin[0].tris));
    }

    #[test]
    fn voids_of_many_triangles_never_exhaust_the_stack() {
        // Two revolves of 64 corners each, the one cutting the other, on a small stack: done, and quickly.
        let ring: Vec<Value> = (0..MAX_PROFILE)
            .map(|k| (k as f64 * std::f64::consts::TAU / MAX_PROFILE as f64).sin_cos())
            .map(|(s, c)| json!([400.0 + 100.0 * c, 300.0 + 100.0 * s]))
            .collect();
        let worked = std::thread::Builder::new()
            .stack_size(256 * 1024)
            .spawn(move || {
                let started = std::time::Instant::now();
                let solid = json!({"plane": "xz", "profile": ring, "axis": [[0, 0], [0, 1]], "to": 360});
                let void =
                    json!({"profile": [[-1000, -1000], [1000, -1000], [1000, 0], [-1000, 0]], "from": -10, "to": 1000, "void": true});
                (built(json!([solid, void])), started.elapsed())
            })
            .unwrap()
            .join()
            .unwrap();
        let (pieces, took) = worked;
        let pieces = pieces.unwrap();
        assert!(volume(&pieces[0].tris) > 0.0 && took.as_secs_f64() < 10.0, "{took:?}: a hang, not a slow machine");
    }

    /// A one-type lighting object holding `connectors`.
    fn lamp(connectors: Value) -> ObjectDefinition {
        serde_json::from_value(json!({
            "category": "lighting",
            "parameters": [{"name": "Load", "kind": "number", "value": 0}],
            "types": {"9 W": {"Load": 9}, "18 W": {"Load": 18}},
            "connectors": connectors
        }))
        .unwrap()
    }

    fn power() -> Value {
        json!({"kind": "power", "system": "power-balanced", "poles": 1, "voltage": 127, "load_va": "Load", "power_factor": 0.9,
               "classification": "lighting"})
    }

    #[test]
    fn an_object_holds_connectors_and_a_connector_reads_its_load_from_the_type() {
        let f = lamp(json!([power()]));
        assert_eq!(f.check(&|_| true), Ok(()));
        for (t, load) in [("9 W", 9.0), ("18 W", 18.0)] {
            let c = f.connector_values(t, &BTreeMap::new()).unwrap();
            assert_eq!(c.len(), 1);
            assert_eq!((c[0].kind, c[0].system, c[0].poles), (ConnectorKind::Power, Some(ConnectorSystem::PowerBalanced), 1));
            assert_eq!((c[0].voltage, c[0].load_va, c[0].power_factor), (127.0, load, 0.9));
            assert_eq!((c[0].load_va_by_phase.clone(), c[0].classification.as_str()), (vec![load], "lighting"));
        }
        // Written back as it was read, so a loaded object file keeps them.
        let back: ObjectDefinition = serde_json::from_value(serde_json::to_value(&f).unwrap()).unwrap();
        assert_eq!(back, f);
    }

    #[test]
    fn an_object_without_connectors_is_as_it_was() {
        let f: ObjectDefinition = serde_json::from_value(json!({"types": {"A": {}}})).unwrap();
        assert!(f.connectors.is_empty());
        assert_eq!(f.check(&|_| true), Ok(()));
        assert!(serde_json::to_value(&f).unwrap().get("connectors").is_none(), "an empty list isn't written");
        assert!(f.connector_values("A", &BTreeMap::new()).unwrap().is_empty());
    }

    #[test]
    fn two_power_connectors_are_refused_and_the_message_says_so() {
        let e = lamp(json!([power(), power()])).check(&|_| true).unwrap_err();
        assert!(e.contains("two power connectors") && e.contains("keep one"), "{e}");
        // A switch beside a power connector is no second power connector.
        let sw = json!({"kind": "switch", "system": "switch"});
        assert_eq!(lamp(json!([power(), sw])).check(&|_| true), Ok(()));
    }

    #[test]
    fn a_connector_is_checked_for_what_it_says() {
        let bad = |change: Value, says: &str| {
            let mut c = power();
            c.as_object_mut().unwrap().extend(change.as_object().unwrap().clone());
            let e = lamp(json!([c])).check(&|_| true).unwrap_err();
            assert!(e.contains(says), "{change}: {e}");
        };
        bad(json!({"system": "switch"}), "system");
        bad(json!({"poles": 0}), "poles");
        bad(json!({"poles": 4}), "poles");
        bad(json!({"voltage": 0}), "voltage");
        bad(json!({"voltage": -127}), "voltage");
        bad(json!({"voltage": 1e12}), "voltage");
        bad(json!({"power_factor": 0}), "power factor");
        bad(json!({"power_factor": 1.5}), "power factor");
        bad(json!({"load_va": -1}), "load");
        bad(json!({"load_va": 1e300}), "load");
        bad(json!({"load_va": "Nope"}), "Nope");
        bad(json!({"load_va": [1, 2]}), "per phase");
        bad(json!({"classification": "x".repeat(MAX_TEXT + 1)}), "classification");
        let sw = |extra: Value| {
            let mut c = json!({"kind": "switch", "system": "switch"});
            c.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
            lamp(json!([c])).check(&|_| true)
        };
        assert_eq!(sw(json!({})), Ok(()));
        assert!(sw(json!({"load_va": 10})).unwrap_err().contains("switch"));
        assert!(sw(json!({"system": "power-balanced"})).unwrap_err().contains("system"));
        let many: Vec<Value> = (0..=MAX_CONNECTORS).map(|_| json!({"kind": "switch", "system": "switch"})).collect();
        assert!(lamp(json!(many)).check(&|_| true).unwrap_err().contains("connectors"));
    }

    #[test]
    fn an_unbalanced_connector_may_load_each_phase_differently() {
        let f = lamp(json!([{"kind": "power", "system": "power-unbalanced", "poles": 3, "voltage": 220,
                              "load_va": [1000, 2000, "Load"], "power_factor": 0.8}]));
        assert_eq!(f.check(&|_| true), Ok(()));
        let c = &f.connector_values("9 W", &BTreeMap::new()).unwrap()[0];
        assert_eq!(c.load_va_by_phase, vec![1000.0, 2000.0, 9.0]);
        assert_eq!(c.load_va, 3009.0);
        // A single number is shared out evenly; a balanced connector takes no list.
        let shared = lamp(json!([{"kind": "power", "system": "power-unbalanced", "poles": 3, "voltage": 220, "load_va": 3000}]));
        assert_eq!(shared.connector_values("9 W", &BTreeMap::new()).unwrap()[0].load_va_by_phase, vec![1000.0; 3]);
        let e = lamp(json!([{"kind": "power", "system": "power-balanced", "poles": 3, "voltage": 220, "load_va": [1, 2, 3]}]))
            .check(&|_| true)
            .unwrap_err();
        assert!(e.contains("balanced"), "{e}");
    }
}
