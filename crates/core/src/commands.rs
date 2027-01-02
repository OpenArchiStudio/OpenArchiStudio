//! The command set: everything the CLI, scripts and MCP can do. Parameters are JSON, lengths are
//! millimetres. Commands build elements; [`Model::check`] then validates the whole model, so a
//! command only has to read its parameters carefully.

use crate::cad::Cad;
use crate::cad::Colors;
use crate::cloud;
use crate::cloud::Cloud;
use crate::engine::Command;
use crate::engine::Files;
use crate::engine::Run;
use crate::engine::Session;
use crate::engine::same_file;
use crate::favorites;
use crate::favorites::Favorites;
use crate::favorites::MaterialEntry;
use crate::favorites::ObjectEntry;
use crate::fills::FillPattern;
use crate::fills::FilledRegion;
use crate::fills::FilledRegionType;
use crate::fills::Target;
use crate::geom;
use crate::geom::P2;
use crate::graphics;
use crate::graphics::Graphics;
use crate::graphics::Group;
use crate::graphics::Look;
use crate::graphics::Override;
use crate::graphics::ViewTemplate;
use crate::language::Language;
use crate::library::Kind as LibKind;
use crate::lines::DetailLine;
use crate::lines::LineStyle;
use crate::massing;
use crate::memory;
use crate::model::Annotation;
use crate::model::BuildingMaterial;
use crate::model::CEILING_HEIGHT;
use crate::model::CadImport;
use crate::model::Ceiling;
use crate::model::CeilingType;
use crate::model::Column;
use crate::model::ColumnType;
use crate::model::Component;
use crate::model::DEFAULT_HEIGHT;
use crate::model::DetailView;
use crate::model::DimKind;
use crate::model::Dimension;
use crate::model::Dimension3D;
use crate::model::Element;
use crate::model::End;
use crate::model::Extrusion;
use crate::model::Face;
use crate::model::Facing;
use crate::model::Flips;
use crate::model::Floor;
use crate::model::FloorType;
use crate::model::FramingMember;
use crate::model::FramingRule;
use crate::model::FramingSystem;
use crate::model::Grid;
use crate::model::Guid;
use crate::model::HostRef;
use crate::model::Hosted;
use crate::model::Id;
use crate::model::Key;
use crate::model::Landing;
use crate::model::Layer;
use crate::model::LeaderKind;
use crate::model::Level;
use crate::model::Line;
use crate::model::Location;
use crate::model::MAX_COORD;
use crate::model::MAX_POINTS;
use crate::model::MAX_SLOPE;
use crate::model::MAX_TEXT;
use crate::model::Mass;
use crate::model::MemberSection;
use crate::model::Model;
use crate::model::Note;
use crate::model::Opening;
use crate::model::OpeningType;
use crate::model::Orient;
use crate::model::PARAMETER_CATEGORIES;
use crate::model::ParameterKind;
use crate::model::Pattern;
use crate::model::PatternLayer;
use crate::model::Perspective;
use crate::model::PlanView;
use crate::model::PliesAxis;
use crate::model::PointCloud;
use crate::model::ProjectParameter;
use crate::model::PropertyLine;
use crate::model::Railing;
use crate::model::RailingType;
use crate::model::Ramp;
use crate::model::Rebar;
use crate::model::Ref3;
use crate::model::Reference;
use crate::model::Roof;
use crate::model::RoofType;
use crate::model::Room;
use crate::model::RoomArea;
use crate::model::RoomSeparator;
use crate::model::STAIR_WIDTH;
use crate::model::Schedule;
use crate::model::Scope;
use crate::model::Section;
use crate::model::SectionBox;
use crate::model::Shaft;
use crate::model::Sheet;
use crate::model::SheetOrientation;
use crate::model::Side;
use crate::model::Spot;
use crate::model::Stair;
use crate::model::SystemKind;
use crate::model::TOL;
use crate::model::Tag;
use crate::model::Toposolid;
use crate::model::Unbound;
use crate::model::View3D;
use crate::model::Viewport;
use crate::model::Wall;
use crate::model::WallArea;
use crate::model::WallType;
use crate::paint;
use crate::pdf;
use crate::phasing;
use crate::rebar;
use crate::render;
use crate::schedule;
use crate::sheet;
use crate::sketch;
use crate::sketch::SketchLine;
use crate::snap;
use crate::stairs;
use crate::table::Cell;
use crate::table::Column as TableColumn;
use crate::table::Merge;
use crate::table::Table as TableAnnotation;
use crate::table::TableKind;
use crate::table::TableStyle;
use crate::texture;
use crate::texture::Kind;
use crate::texture::Picture;
use crate::texture::Texture;
use crate::units::Units;
use crate::view3d;
use crate::walls;
use crate::walls::Face as WallFace;
use crate::walls::stacked;
use crate::workplane::Surface;
use crate::workplane::WorkPlane;
pub use openarchistudio_exchange::commands::*;
use openarchistudio_i18n::msg;
use openarchistudio_i18n::ui_msg;
use serde_json::Map;
use serde_json::Value;
use serde_json::json;
use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;

mod arranging;

mod bars;

mod carrier;

mod catalogue;

pub mod objects;

mod quantities;

mod rebar_detail;

mod work_plane;

mod writer;

mod adaptive;

mod building;

mod definitions;

mod drawings;

mod electrical;

mod files;

mod grounds;

mod imports;

mod looks;

mod masses;

mod materials;

mod modify;

mod morphs;

mod moving;

mod naming;

mod note_types;

mod notes;

mod osm;

mod params;

mod pictures;

mod project_place;

mod publishing;

mod queries;

mod removal;

mod roofs;

mod runs;

mod settings;

mod shaping;

mod sizing;

mod drawing_update;
mod solids;

mod stairways;

mod standards;

mod structure;

mod styles;

mod surrounds;

pub(crate) mod transfer;

mod types;

use adaptive::*;
use arranging::*;
pub use building::*;
pub(crate) use definitions::*;
pub use drawings::*;
use electrical::*;
pub use files::*;
use grounds::*;
pub(crate) use imports::*;
pub(crate) use looks::*;
use masses::*;
use materials::*;
use modify::*;
use morphs::*;
pub use morphs::{morph_edited, morph_of};
pub(crate) use moving::*;
pub(crate) use naming::*;
use note_types::*;
pub use notes::*;
pub use osm::*;
pub use params::*;
use pictures::*;
use project_place::*;
use publishing::*;
use queries::*;
pub(crate) use removal::*;
pub use roofs::*;
pub use runs::*;
use settings::*;
use shaping::*;
use sizing::*;
use stairways::*;
use standards::*;
pub use structure::*;
pub(crate) use styles::*;
use transfer::*;
use types::*;

type R = Result<Value, String>;

const fn edit(id: &'static str, label: &'static str, params: &'static str, run: Run) -> Command {
    Command { id, label, params, run, undoable: true, menu: None, files: Files::None }
}

/// A command that is no undo step: it only reads, or replaces the whole project.
const fn other(id: &'static str, label: &'static str, params: &'static str, run: Run) -> Command {
    Command { id, label, params, run, undoable: false, menu: None, files: Files::None }
}

/// An [`edit`] that touches the disk.
const fn edit_files(id: &'static str, label: &'static str, params: &'static str, run: Run, files: Files) -> Command {
    Command { id, label, params, run, undoable: true, menu: None, files }
}

/// An [`other`] that touches the disk.
const fn other_files(id: &'static str, label: &'static str, params: &'static str, run: Run, files: Files) -> Command {
    Command { id, label, params, run, undoable: false, menu: None, files }
}

pub static ALL: &[Command] = &[
    other_files(
        "object_export",
        ui_msg!("Export Objects"),
        "{objects:[name or permanent ID,...], path, origin?, license?} save one .oas source or a portable .oaslib with materials and revisions",
        objects::export,
        Files::Write,
    ),
    other_files(
        "library_sources",
        ui_msg!("Find Libraries"),
        "{port?} list installed Archicad library locations. A local automation port requests loaded libraries from the running instance via Tapir. No files are imported",
        objects::sources,
        Files::Read,
    ),
    other_files(
        "library_scan",
        ui_msg!("Inspect Object Library"),
        "{paths:[file or folder,...] or collection:\"starter\", settings?:{index?, guids?:[GUIDs without PLN/PLA], scale?, role?:2d|3d, sizes_mm?:{A?,B?,ZZYZX?}}, details?} settings.index lists the parts of a library of any size with their GUIDs and translates none. Include one PLN or PLA to filter by placed objects. Inventory of library sources including linked dependencies and translation status for each input. No project changes. details includes translated definitions",
        objects::scan,
        Files::Read,
    ),
    edit_files(
        "library_import",
        ui_msg!("Import Object Library"),
        "{paths:[file or folder,...] or collection:\"starter\", settings?:{guids?:[GUIDs without PLN/PLA], scale?, role?:2d|3d, sizes_mm?:{A?,B?,ZZYZX?}}, select?:[relative paths], allow_partial?, allow_static?, update?} allow_static accepts fixed geometry at default input values. Load the selected library objects in one undo step. Missing geometry is skipped, and so is a part that fails unless `select` names it. Any number of guids. Existing definitions and partial results are skipped by default",
        objects::import,
        Files::Read,
    ),
    other_files(
        "library_package",
        ui_msg!("Export Objects"),
        "{paths:[file or folder,...], directory, settings?:{guids?:[GUIDs], scale?, role?:2d|3d, sizes_mm?:{A?,B?,ZZYZX?}}, allow_partial?, allow_static?, max_objects?, max_bytes?, origin?, license?} convert a library or selected object GUIDs to standalone .oaslib files in a new folder under directory. Limits apply to each expanded package. See report.jsonl for every source, skipped object and alternate revision. No project changes",
        objects::packages::run,
        Files::Write,
    ),
    edit(
        "object_load",
        ui_msg!("Load Objects"),
        "{objects:[definition,...], update?, materials?, skip_failed?} install validated object definitions in one transaction. With skip_failed one that fails is left out and told of in `skipped`. Reuses the permanent ID. Existing definitions are kept unless update is requested",
        objects::load,
    ),
    edit(
        "object_replace",
        ui_msg!("Replace Objects"),
        "{ids:[placement,...], object?, variant?, apply?, allow_loss?} preview a batch replacement. Match shared parameters by GUID and other inputs by ID, unique role or name within the same kind and scope. If object is omitted, use the exact Archicad library part ID. Set apply to commit in one undo step. Unmatched inputs require allow_loss",
        objects::replace,
    ),
    edit(
        "object_place",
        ui_msg!("Place Object"),
        "{object, variant?, values?: {input: value}, at?: [x,y], level?, angle?, offset?, mirrored?, wall?, sill?, sill_anchor?: {level, offset}, frame_offset?, flip_hand?, flip_facing?, sheet?, view?, fit?, adaptive?} place by permanent ID or name. A hosted object takes a wall and offset or a point on a wall. An annotation takes a sheet or view. A title block takes a sheet and optional fit. Adaptive frames use project coordinates. Values apply to this placement only",
        objects::place,
    ),
    edit(
        "object_compose",
        ui_msg!("Create Object from Selection"),
        "{name, ids:[placement,...]} create a reusable object from free-standing components. Anchor at the first one, preserving variants, individual values, rotation and height. Leave original placements untouched",
        objects::compose,
    ),
    other(
        "object_info",
        ui_msg!("Object Details"),
        "{id, source?} or {object, variant?} inspect an object's editable inputs, variant defaults, local values, linked count and overrides per input. A placement also reports its plan grips and, for objects with snap points, active plan_points in model coordinates (mm), with source_id when known. For door and window grips pass jamb to object_edit to move only that edge. With source:true, read the original parameter table, object and revision GUIDs at import. Source values are independent of later edits",
        objects::info,
    ),
    edit(
        "object_edit",
        ui_msg!("Edit Object"),
        "{id?, object?, variant?, values?: {input: value | null}, jamb?: start | end, keep_head?: bool, reset?, shared?, save_as?} change one placement by id. Null restores an inherited value, reset clears local overrides before editing. With just a door or window width, jamb selects the moving edge by the wall's start or end. The opposite edge stays fixed. Omit jamb to keep the centre. With just the height, keep_head moves the sill to preserve the top elevation. Otherwise the sill stays fixed. A new variant or object resets variant overrides. shared changes the linked variant, preserving individual values. save_as creates a named variant from the current settings. Without an id specify object and variant with shared or save_as",
        objects::edit_object,
    ),
    edit(
        "pick_new_host",
        ui_msg!("Pick New Host"),
        "{id, wall, offset} move one existing door/window to another ordinary straight wall, by id or GUID; offset is its insertion point in mm from the target wall's start (the opening centre for a default object origin). Keeps identity, mark, object/type, instance parameters, sill and hand/facing relative to the target wall's interior/exterior faces. Walls must share a level and base elevation. Pinned openings, curved/slanted/profiled/curtain hosts and group contexts are refused. One undo step; invalid fit changes nothing",
        pick_new_host,
    ),
    other(
        "adaptive_capture",
        ui_msg!("Capture Adaptive Context"),
        "{sources:[{id,host:{type:frame,point}|{type:face|edge|vertex,...}}]} ordered project references captured as full world frames, with persistent source identities; a snapshot, not a live constraint",
        adaptive_capture,
    ),
    edit(
        "adaptive_place",
        ui_msg!("Place Adaptive Instances"),
        "{object,variant?,placements:[{adaptive:{frames,context?,bindings?},at?:[x,y],level?,angle?,offset?,values?}]} batch placement, up to 1000 instances, in one undo step. The frames are the project's (as adaptive_capture gives them): each instance builds on them wherever it stands, holding them in its own axes; `at` defaults to the first frame's point",
        adaptive_place,
    ),
    edit(
        "adaptive_move",
        ui_msg!("Move Adaptive Point"),
        "{id, number, to: [x,y,z]} adaptive point `number` of adaptive component `id` moved to project point `to`, its axes kept: \
         what dragging its grip does",
        adaptive_move,
    ),
    other(
        "adaptive_evaluate",
        ui_msg!("Evaluate Adaptive Placement"),
        "{id} evaluate an adaptive component, returning exact local placement, ordered dependencies, valid geometry and diagnostics for replay",
        adaptive_evaluate,
    ),
    other_files(
        "new",
        ui_msg!("New"),
        "{name?, language?: en|pt|es|sv|cs|fr|de|nl|it|pl|vi|ru, file?, path?, overwrite?, discard_current?} an empty project with Level 1 \
         (0) and Level 2 (3000), named in its language (Nível 1, Nível 2 in Portuguese; Nivel 1, Nivel 2 in Spanish; Nivå 1, Nivå 2 in \
         Swedish; Niveau 1, Niveau 2 in Dutch; Tầng 1, Tầng 2 in Vietnamese; Уровень 1, Уровень 2 in Russian). With `file` the project is written there at once and \
         becomes the session's own: an existing file is refused unless `overwrite: true`, and the current project is saved to its \
         own file first when it has unsaved changes (one that has never been saved is refused unless `discard_current: true`)",
        new,
        Files::Conditional,
    ),
    other_files(
        "open",
        ui_msg!("Open"),
        "{path, as_template?, discard_current?} Open an .arch project or import an Archicad .pln or .pla into a new, unsaved project. \
         Check `compatibility` for omissions and save as .arch. An .ifc is also read into a new project. Files can be as \
         large as the memory the machine has free allows (8 times a project's size, 14 times an IFC's; without the apps' meter, under 256 \
         and 512 MiB) (its `elements` by category, `generic` the components of IFC classes OpenArchiStudio has no element for, `skipped` what was \
         left out and why). The current project is saved to its own file first when it has unsaved changes (one that has never been \
         saved is refused unless `discard_current: true`), and the reply says where in `saved_current`. A .tarch template, or any \
         project with `as_template: true`, is read and let go: its content is a new project with no file, so `save` needs a `path` and \
         never writes over the template; the reply says `template: true`",
        open,
        Files::Read,
    ),
    other_files(
        "ifc_survey",
        ui_msg!("IFC Survey"),
        "{path} what an .ifc file holds, counted: never a product's name, an id or a value, so a file that must not leave the machine can \
         be described by running this and pasting the reply. `schema`, `encoding` (whether the text is UTF-8), `units`, `storeys` (each \
         one's `elevation`, its `placement_z` and the `lowest_product_z` of what it contains, in the file's length unit), `classes` (each \
         IFC class: `count`, `predefined` types, what its `bodies` are made of, `items` (bodies of 1, 2 or 3+ items), and how many are \
         `contained`, `aggregated`, `nested` and `typed`), `property_sets` and `quantity_sets` (name, `count`, the classes they are `on`, \
         the properties or quantities each carries with their types), `relations` by class, and `left_out`, the rows a cap held back (the \
         reply stays under 256 KiB)",
        ifc_survey,
        Files::Read,
    ),
    other("highrise", ui_msg!("Synthetic Highrise"), "{storeys?: 20} replace the project with an original 1–80 storey performance sample", highrise),
    other(
        "tower",
        ui_msg!("Reference Tower"),
        "{storeys?: 100, plate?: reference|small, annotation?: false, sheets?: false} replace the project with the original reference tower \
         of 1–100 storeys, about 10,000 elements and 195 rooms a storey: the baseline the core is measured on \
         (docs/spatial-core-plan.md). The `small` plate measures 36 × 36 m. \
         With `annotation`, each storey's plan is detailed too: about 2,000 detail lines, text notes, filled regions and \
         dimensions on its walls; with `sheets`, a drawing set: each storey's floor plan, ceiling plan and two enlarged \
         halves on sheets of their own (A1-001 to A4-100), with general notes, and the project's 3D view, elevations, \
         section and schedules (A0-000, A5- to A7-)",
        tower,
    ),
    other_files(
        "autosave",
        ui_msg!("Autosave"),
        "{path, compress?} atomically write a recovery snapshot, keeping the project path and undo history. As with `save`, \
         .arch is zipped by default. Use `compress: true` to zip a .barch backup",
        autosave,
        Files::Write,
    ),
    other_files(
        "recover",
        ui_msg!("Recover Autosave"),
        "{path, project?} open and validate a recovery snapshot; Save targets `project`, or asks for Save As without it",
        recover,
        Files::Read,
    ),
    edit_files(
        "insert",
        ui_msg!("Insert from File"),
        "{path, ids?: [id, …], same_parameters?: [name, …]} Insert elements from .arch, .ifc or a local .pln or .pla. \
         Direct Archicad imports include a conversion report in `source`. Use `ids` to select elements by their original IDs. \
         By default all are included, along with what they point at that this project hasn't (a level not asked for is \
         this project's of the same name, where it has one). A whole file reuses a level of the same name only at the same \
         elevation, when the source level has default settings, no viewport on a sheet and no primary plan of its own. \
         Each keeps its id unless this project has that id, and its GUID \
         unless this project has that GUID: then it's a copy, with a GUID of its own (the same file inserted into itself is \
         copied whole). What they point at among themselves follows them. A name or a number taken here gets ` 2`, ` 3`…; \
         types, objects, materials and parameters this project hasn't come by name, and so do the line styles (with their line \
         patterns), fill patterns, filled region types and detail groups a detail line, a filled region or a group uses. Returns `ids` {there: here}, \
         `copies`, `library`, `left_out`",
        insert_from,
        Files::Read,
    ),
    edit_files(
        "link",
        ui_msg!("Link Model"),
        "{path, name?, at?: [x, y], angle?: degrees, by?: manual|base|shared, location?} another project (.arch or .ifc) \
         shown in this one as a reference that \
         can't be edited: its walls, floors, roofs, columns, stairs and the rest of what it builds are \
         drawn in the plans, sections and 3D views, halftone, and snapped to; nothing of it is selected, scheduled, checked or \
         exported. It stands with its origin at `at` (default [0, 0]) turned `angle` about it; its levels stand at their own \
         elevations, on this project's levels at the same height. `path` is read now and again by `reload`, and kept as given: \
         a relative one is relative to this project's file. `name` defaults to the file's. `by: base` puts its Project Base Point \
         on this project's (turned `angle` about it, and raised to it); `by: shared` stands it where its shared coordinates say \
         (its active location, or `location`), by this project's active location: worked out each time it is drawn, never \
         written into its file. Returns `id`, `name`, `elements`, and where it stands: `at`, `angle`, `raised`",
        link_model,
        Files::Read,
    )
    .menu("Manage > Link Model"),
    other_files(
        "reload",
        ui_msg!("Reload Links"),
        "{id?} read the file of the link `id` again, for every link of that file, loading it if it was unloaded; or, without \
         `id`, the file of every link that is loaded: for a project that changed on disk. Returns `reloaded` (the links' names) \
         and `failed` ({name, error})",
        reload,
        Files::Read,
    ),
    edit_files(
        "reload_from",
        ui_msg!("Reload From"),
        "{id, path} Reload From, as Manage Links has it: the file `path` (an .arch or .ifc) read in place of the one \
         link `id` reads, for every link of that file, each staying where it stands and loaded again if it was unloaded. A \
         relative `path` is relative to this project's file. A file that can't be read changes nothing. Returns `path`, \
         `links` (their names) and `elements`, how many the file holds",
        reload_from,
        Files::Read,
    ),
    edit(
        "unload",
        ui_msg!("Unload Link"),
        "{id} unloads link `id`'s file, as Manage Links does: every link of that file stays where it stands and draws \
         nothing, and opening the project doesn't read it, until `reload` names one of them. Returns `unloaded` (the links' \
         names) and `path`",
        unload,
    ),
    other(
        "assets",
        ui_msg!("Asset Manager"),
        "{kind?: materials|fill_types|fill_patterns|line_patterns|line_styles|pictures|wall_layers|floor_layers|roof_layers|ceiling_layers} what the project draws with, as the \
         Asset Manager lists it: a list for each kind (`kind` answers its own alone), a row each with its `name`, library `id` \
         and `guid`, `uses` and `used_by`, where it is used: `{kind: element, id, category}` (a detail line its style, a face \
         painted its material, a filled region its type), `{kind: type, category, name, what}` (a wall type's layer, a pipe \
         type's material), or `{kind, name}` of an object, a material (its picture and fill patterns), a fill_type (its \
         patterns), a line_style (its pattern), a grid_type, a view_template, a group (a member of its type) or a \
         phase_override. A picture has its `size`, px, and `label`, the name it came in with. It changes nothing",
        assets,
    )
    .menu("Manage > Asset Manager"),
    edit(
        "delete_assets",
        ui_msg!("Delete Assets"),
        "{materials?: [name, …], fill_types?, fill_patterns?, line_patterns?, line_styles?, pictures?, wall_layers?, floor_layers?, roof_layers?, ceiling_layers?} takes the named assets \
         out of the project, as the Asset Manager's Delete does: refused, saying what uses it, for one something else uses \
         (what is among those named, as a material's own picture, goes with it). Returns `deleted` ({kind, name})",
        delete_assets,
    ),
    other_files(
        "export_assets",
        ui_msg!("Export Assets"),
        "{path, materials?: [name, …], fill_types?, fill_patterns?, line_patterns?, line_styles?, pictures?, wall_layers?, floor_layers?, roof_layers?, ceiling_layers?} writes the \
         project's assets to a .oasassets file, to bring into another project with `import_assets`: those the lists name (a list \
         given as true takes every asset of its kind), or with none, every asset. What they need goes with them: a material's \
         fill patterns and picture, a fill type's patterns, a line style's line pattern. A .oasassets is a zip: `assets.json` (each \
         asset by name, with its GUID and its value as a project file writes it) and each picture as `images/<id>.png` or \
         `.jpg`, the file the project holds. Returns `path` and how many of each kind it holds",
        export_assets,
        Files::Write,
    ),
    edit_files(
        "import_assets",
        ui_msg!("Import Assets"),
        "{path, materials?: [name, …], fill_types?, fill_patterns?, line_patterns?, line_styles?, pictures?, wall_layers?, floor_layers?, roof_layers?, ceiling_layers?, existing?: \
         skip|replace|rename} brings the assets of a .oasassets file (`export_assets`) into the project: those the lists name (true \
         for every asset of a kind), or with none, all of them, and what they need. An asset whose name the project has is \
         `existing`: skip (the default) keeps the project's, and what needs it uses it; replace puts the file's in its place; \
         rename brings it in as `name 2`, `name 3`…, and what came with it names it so. A picture the project holds (the \
         same pixels) is the project's. Each new asset keeps its GUID where the project has none of it. An asset this version \
         can't read is left out and said; a file of a newer format is refused. Returns `added`, `replaced`, `skipped`, \
         `renamed` ({kind, from, to}) and `left_out` ({kind, name, why})",
        import_assets,
        Files::Read,
    ),
    other_files(
        "links",
        ui_msg!("Manage Links"),
        "{kind?: projects|ifc|cad|pdf|images|clouds|models} every file the project reads from elsewhere. \
         A list for each kind (`kind` answers its own alone), one row for each file however many instances place \
         it. A row has `name`, `path` as the project keeps it (null for what was imported and keeps no path), `path_type` \
         (relative to this project's file, or absolute), `resolved` (where that is), `status` (loaded, not loaded, not found, or \
         imported: held in the project and not read again), `instances` (how many elements place it) and their `ids` (a link's, with each one's `names`); a CAD \
         drawing's and a scan's `source`, the file it came from. It changes nothing",
        links,
        Files::Read,
    )
    .menu("Manage > Manage Links"),
    other_files(
        "save",
        ui_msg!("Save"),
        "{path?, ifc_origin?, compress?} .arch saves the project (Save As with a path); .tarch saves it as a template, which `open` starts \
         a new project from, and the project keeps its own file (the reply says `template: true`). .arch is zipped by \
         default. Use `compress: false` for plain JSON or `compress: true` to zip a template. \
         `open` reads either form. .ifc exports IFC4, its \
         coordinates' origin at `ifc_origin`: internal (the default), base (the Project Base Point), survey (the Survey Point) or \
         shared (the map's coordinates themselves), with the active location's IfcMapConversion and IfcProjectedCRS, true north, \
         and the site's latitude and longitude where the project has a CRS; .glb exports the default 3D view's scene as \
         glTF 2.0 (metres, y up, a node for each element named by its id, GUID and category in `extras`; returns `elements` and \
         `triangles`); .svg or .png exports the lowest level's plan; .pdf prints every sheet, a page each",
        save,
        Files::Write,
    ),
    other_files(
        "export",
        ui_msg!("Export"),
        "{format, view?, views?, print_set?, path?, folder?, name?, folders?: flat|by_format, combine?, overwrite?: false, page?, quality?, \
         ifc_origin?, selected?, pdf?} \
         writes views, sheets, schedules or the project out as `format` (an id or an extension from `export_formats`: pdf, svg, \
         png, ifc4, glb, csv, xlsx…). `view` (or a list, `views`) is an element's id or GUID, a view's name or a sheet's number; \
         none or `project` is the whole project (model formats only); `print_set` names a set's views and sheets (`print_set`). `path` writes one file there (several views to a PDF go \
         in it as pages); or `folder` takes a file each, named by the `name` template (`{SheetNumber} - {SheetName}`, `{ViewName}`, \
         `{ProjectName}`, `{ViewType}`, `{Level}`, `{Scale}`, `{Format}`, `{Date}`, `{Time}`; `/` makes folders), numbered rather \
         than written over unless `overwrite`; `combine` names the one file each format that holds pages puts them all in. \
         `page`: {paper?: A3|ARCH D|Letter…, size?: [w,h] mm, orientation?: auto|landscape|portrait, margin?: mm, scale?: \
         original|fit|{custom: n}, anchor?: centre|top_left…, colour?: colour|grey|black, hairlines?, dpi?: 150, region?: [x1, y1, \
         x2, y2] (only what lies inside: a plan's model mm, a sheet's paper mm; every drawing format), pages?: [first, \
         last] or \"1, 3, 5-7\"}. `pdf`: {archive?: none|a1b|a2b|a2u|a3b|a4 (PDF/A, checked as it is written: a file that wouldn't be one \
         isn't written), version?: \"1.4\" to \"2.0\" (1.7), raster? (each page a picture at `page.dpi`), cut_marks? (the pages \
         of a tiled drawing get hairlines in the margin where they meet), title?, author?, subject?, keywords?: [..], creator?, producer? (omitted/null: defaults; blank: omit; otherwise as given)}. \
         `ifc_origin` is IFC's, as `save` takes it; `selected` (ids or GUIDs) the elements a BCF topic is about. Returns `written` ({path, format, of}) and `failed` ({of, format, \
         error})",
        export,
        Files::Write,
    ),
    other_files(
        "publish",
        ui_msg!("Publish"),
        "{name, folder?} writes publishing set `name` (`publish_set`) out: each of its folders' print sets as its format, \
         under the set's own folder (beside the project's file unless absolute) or under `folder` when given. Returns what \
         `export` returns: `written` (each file's path, format and what it is of), `failed` (what wasn't written and why; \
         the rest go on) and `cancelled`",
        publish,
        Files::Write,
    ),
    other(
        "export_formats",
        ui_msg!("Export Formats"),
        "{} the formats `export` writes: each one's `id`, `label`, `extension`, `family`, `status` (stable, experimental or \
         planned: listed, not written yet), what it `takes` (drawing, table, model), whether it `combines` sources in one \
         file and lays drawings on pages (`paged`); and the `tokens` a file name template may hold",
        export_formats,
    ),
    other(
        "undo",
        ui_msg!("Undo"),
        "{count?} takes back the last `count` steps (1 by default). In a Co-Work session, the caller's own last `count` edits, wherever \
         they are in the history; refused, saying who, when someone changed the same elements or the project's settings after them",
        undo,
    ),
    other(
        "redo",
        ui_msg!("Redo"),
        "{count?} does again the last `count` steps undone (1 by default). In a Co-Work session, the caller's own last `count` undos",
        redo,
    ),
    edit(
        "level",
        ui_msg!("Level"),
        "{elevation, name?, type?, extent?: [[x,y],[x,y]], elevation_base?: base|survey} a level at an elevation in mm (internal); \
         `extent`, the rectangle in plan its plane stretches over (south-west corner, then north-east), where sections, \
         elevations and the 3D view show it (without one, the model's, a metre past it); `elevation_base`, what its head shows \
         its elevation from: the Project Base Point (the default) or the Survey Point, the shared coordinates; `type`, the \
         level type its label draws in (`level_type`; the default without one). The reply gives `type` and `elevation_text`",
        level,
    )
    .menu("Architecture > Level"),
    edit(
        "grid",
        ui_msg!("Grid"),
        "{start: [x,y], end: [x,y], name?, type?} a grid line of the project's grid type `type` (its default type \
         without one); names follow the last grid: 1, 2… or A, B…",
        grid,
    )
    .menu("Architecture > Grid"),
    edit(
        "reference_plane",
        ui_msg!("Reference Plane"),
        "{start, end, up?: [x,y,z], name?, level?} a reference plane of the project: drawn along the line from `start` to `end` \
         ([x, y] on `level`, the lowest by default, or [x, y, z]), its other direction `up` (the vertical by default, so a line \
         drawn in plan makes an upright plane; tilt `up` for a sloped one). Work plane-based components are placed on it \
         (`component` `host`) and move with it; deleting it deletes them. A name is one plane's",
        work_plane::reference_plane,
    )
    .menu("Architecture > Reference Plane"),
    edit(
        "edit_work_plane",
        ui_msg!("Edit Work Plane"),
        "{ids, host: {level: name|id} | {plane: name|id|GUID} | {face: {element: id|GUID, face}}} puts components on a level \
         (at their plan point, on it), a reference plane of the project or a face of a wall, a floor, a ceiling or a roof \
         (taken onto it; one from another plane or face keeps its Offset from Host). \
         {object, form | ref_line: id|GUID, host: {plane: name|id|GUID} | {line, face} | a name as the Work Plane dialog \
         lists it (`Reference Line 1 : Vertical`), keep?, dry_run?} puts an object's form \
         or reference line on another of its planes: it moves with the plane, keeping its profile \
         and start and end in the new plane's axes; with `keep` it stays where it is, which only a plane parallel to its old \
         one allows (a reference line, only one it already lies on)",
        work_plane::edit_work_plane,
    ),
    edit_files(
        "point_cloud",
        ui_msg!("Point Cloud"),
        "{path | cloud, name?, level?, at?: [x, y], offset?, angle?, units?, spacing?, origin?, acquire?, index?, index_dir?} brings in a laser scan (`path`: \
         PTS, XYZ, PLY, LAS, LAZ (COPC too) or E57 (each of its scans placed by its pose), or a list of the files of one scan's stations, brought in as one; `units` of its coordinates mm, \
         cm, m (the default), in or ft; one point kept in each cube `spacing` mm wide) or places one the project holds again \
         (`cloud`, its name), as an element: its middle on `at` (the origin) and its foot on the level, or with `origin: file` \
         where its file's coordinates put it, or with `origin: shared` where they put it as the map's, by the active location \
         (`acquire: true` first sets the location from the scan, so its middle lands at the origin and its foot on 0); `offset` raises its middle over the level, `angle` turns it. Returns its id, the \
         scan's name, the points kept and read, and where its middle was in the file. `index` (true, false or auto, the \
         default: files over 64 MB) keeps every point in an index, `<project>_clouds/<name>.oaspc` beside the project (beside \
         the scan's file, `<name>.oaspc`, while the project has no file), which views read as they zoom in; the project holds only the top of it (and `spacing` isn't used), \
         and the reply gives the index's `path`, `count` and `bytes`. `index_dir` puts it in that folder instead, named \
         `<project>_<name>.oaspc` (a desktop's Point cloud index folder)",
        point_cloud,
        Files::Read,
    ),
    edit_files(
        "point_cloud_index",
        ui_msg!("Point Cloud Index"),
        "{cloud?, action?: find | info | rebuild | move | copy | delete | purge, path?, to?} looks after a scan's index (a \
         `.oaspc` file, which `point_cloud` with `index` built). `find` (the default) finds it again: at `path`, which must be \
         that scan's index, or where the project holds it, where it was built, or in the session's folder of indexes; a view \
         draws the top of a scan whose index can't be found, and `open` lists those as `clouds_not_indexed`. `info` says where \
         it is, its bytes and points, whether it's open and the files it came from. `rebuild` builds it again from those files, \
         where it is, or, when it's another project's (in a `<name>_clouds/` folder not this project's, as after `save` to \
         another name), beside this project, leaving that one's (`left`). `move` and `copy` take it to `to` (beside the \
         project when relative) or where this project keeps its indexes, never over a file already there. `delete` deletes \
         its file and lets it go, the scan keeping the top the project holds. `purge` (no `cloud`) deletes the indexes in the \
         project's folder of them (`<project>_clouds/`) and the session's that no scan names, what deleted scans left behind",
        point_cloud_index,
        Files::Write,
    ),
    edit_files(
        "import_mesh",
        ui_msg!("Import Mesh"),
        "{path, name?, level?, at?: [x, y], units?, up?} uses `name` for otherwise unnamed objects and brings in the 3D objects of an OBJ (with the MTL library it names) or a glTF \
         2.0 (`.gltf` with its buffers, or `.glb`): each object of the file (an OBJ's `o` or `g`, a glTF's node with a mesh) a \
         Generic Model object of its name, made of its triangles grouped by material, and placed where the file has it, on \
         `level` (the lowest by default) with the file's origin on `at` (the project's origin unless given). `units` of an \
         OBJ: mm, cm, m (the default), in or ft; `up`, the axis its file stands on: y (the default, as most programs write \
         OBJ) or z. A glTF is in metres with y up, as its specification says. The file's materials come in with their \
         colours and opacity, where the project has none of their name. Returns `components` and `objects` made and what was \
         `left_out` (lines and points, textures, a compressed mesh, an object past what an object may hold)",
        import_mesh,
        Files::Read,
    ),
    edit_files(
        "reload_mesh",
        ui_msg!("Reload 3D Model"),
        "{path, from?} reads the 3D model `path` again (an OBJ or glTF brought in by `import_mesh`, its path as `links` lists it \
         under `models`), or with `from` another file in its place (Reload From): each object made from it has its forms \
         rebuilt from the object of its name, about the point it stood on, so its components stay where they are and show what \
         the file holds now. Returns `path`, `reloaded` (the objects) and `missing` (those whose object the file no longer has, \
         left as they were)",
        reload_mesh,
        Files::Read,
    ),
    edit_files(
        "import_cad",
        ui_msg!("Import CAD"),
        "{path | cad, name?, level?, view?, at?: [x, y], position?, acquire?, units?, scale?, angle?, layers?, colors?, link?} brings in a \
         DXF drawing (`path`: an ASCII DXF of any version, or a DWG, which the desktop and the command line read as DXF) or places one the project holds again (`cad`, \
         its name), as an element in every plan of `level`, or with `view` (a plan) in that view only. `units` of the drawing: \
         auto (the default: what its file says, else mm), mm, cm, m, in or ft; or `scale`, mm to each of its units. `position`: \
         center (the default: the middle of the drawing on `at`, the origin unless given), origin (its origin on `at`) or \
         shared (where its coordinates, the map's, put it by the active location, turned and scaled to match; `acquire: true` \
         first sets the location from the drawing, so its middle lands at the origin); \
         `angle` turns it about `at`, degrees. `layers`: visible (the default: those its file has on and thawed), all, or a list \
         of those to show. `colors`: preserve (the default), invert or black. `link: true` remembers the file, so `reload_cad` \
         and opening the project read it again. Returns its id, the drawing's name, its unit, entities and layers, its extents \
         in the model, how many entities lie far from the rest (they're left out of its extents) and what was left out, with `notes` on what a DWG's read left out, \
         and `elevations`: how many of its lines, polylines and points have an elevation (z) and their range, mm, by layer \
         (`{\"count\": 0}` when none has). Most programs write a flat drawing's lines at 0, so a range that isn't all 0 is \
         what tells a contour map",
        import_cad,
        Files::Read,
    ),
    edit_files(
        "image",
        ui_msg!("Image"),
        "{path | picture, name?, level?, view?, sheet?, at?: [x, y], width?, crop?: [left,bottom,right,top], link?, page?, front?, snaps?} places a picture (frame in source fractions, with blank margins beyond the page) on a `sheet` in paper mm, or in the plans of `level` (the \
         first unless given), or with `view` (a plan) in that view only. A PDF's \
         `page` (the first unless given) is drawn over white at up to 150 dpi and 4096 px a side, and placed at its paper's \
         size at the plan's scale unless `width` says, so a drawing made at that scale lies true. A PNG, JPEG or WebP file (`path`, taken into \
         the project as it is, a JPEG staying a JPEG, halved to fit 4096 px a side; one picture for the same file) or a picture the project holds (`picture`, its \
         id from `assets`). Its middle stands on `at` (the origin unless given), `width` mm across (10 mm a pixel unless \
         given), as tall as its pixels say; it is drawn under the model, as a CAD import is, and moves and copies as any \
         element. `link: true` keeps its file, which `reload_image` and Manage Links read again. `front: true` draws it over \
         the model. `snaps: true` (a PDF's, `modify` sets it after) snaps to its lines and its shapes' edges, their ends and \
         middles, as a CAD import's; its letters aren't snapped to. A PDF's text is drawn in the \
         fonts it embeds; one it only names, if of a standard family (Arial or Helvetica, Times New Roman, Courier New), in \
         this computer's font of it or one of the same widths (Liberation), else in a stand-in. Returns `id`, `picture`, `size` (px), `width` and `height` \
         (mm), and `missing_fonts`, the fonts drawn in a stand-in, when there are any",
        image,
        Files::Read,
    ),
    other_files(
        "pdf_pages",
        ui_msg!("PDF Pages"),
        "{path} the pages of a PDF, which `image` places one of: `pages` [{page, size: [w, h]}], each page's size on paper, mm. It \
         changes nothing",
        pdf_pages,
        Files::Read,
    ),
    edit_files(
        "reload_image",
        ui_msg!("Reload Image"),
        "{id, path?, page?} or {master, slot, path?, page?} reads the linked file again (a PDF's page again, or `page`), for every image placed from it; with `path`, Reload From: that file \
         in its place (an image brought in unlinked too), linked to it from then on. Each keeps its middle and its width. \
         Returns `picture`, `images` (element ids) and `masters` (master names and one-based picture slots)",
        reload_image,
        Files::Read,
    ),
    edit(
        "cad_layers",
        ui_msg!("CAD Layers"),
        "{id, hide?: [layer, …], show?: [layer, …], view?} a CAD import's layers, each with its colour and linetype and whether \
         it's shown; `hide` and `show` change which it shows in every view, or with `view` in that view only (its \
         Visibility/Graphics, by the drawing's name)",
        cad_layers,
    ),
    edit_files(
        "reload_cad",
        ui_msg!("Reload CAD"),
        "{cad, path?} reads a linked CAD drawing's file again, so every import of it shows what the file holds now (opening the \
         project does too); with `path`, Reload From: reads that file in its place (an imported drawing too), linked to it from \
         then on. Returns whether it changed",
        reload_cad,
        Files::Read,
    ),
    other(
        "cad_query",
        ui_msg!("Query"),
        "{id, at: [x, y], reach?} what of a CAD import lies nearest `at`, within `reach` mm (100 unless given): its kind, layer, \
         colour, linetype and weight, and its `z`, mm, when it has an elevation: one number, or one for \
         each of its points (a 3D polyline)",
        cad_query,
    ),
    edit(
        "wall",
        msg!("Wall"),
        "{points: [[x,y],…], closed?, type?, level?, top_level?, top_offset?, height?, base_offset?, arc?, slant?, location?, reference_offset?, attach_top?, \
         attach_base?, trim_top?, top_cuts?, room_bounding?, room_area?, plan_profile?, exterior_edges?, takeoff_order?} `takeoff_order` is [group, position]. \
         For ordered square corners count the overlap towards the thicker wall, breaking ties by earlier group then position. \
         On an upright straight basic wall, top_cuts accepts up to 16 planes {height, along, across, range?}. Each limits height above the base to \n         height + along*x + across*y, with x measured from the start and y to the left, in mm. Optional range [nx,ny,lo,hi] limits the cut to \n         lo <= nx*x + ny*y <= hi with unit direction [nx,ny]. Use modify with top_cuts:[] to remove them. \n         With trim_top, cut at the outer surface of a roof, floor or \
         freestanding canopy without extending the wall. For a straight upright wall, `plan_profile` is an optional unclosed ring \
         of [fraction along the location line, mm to its left]. `exterior_edges` lists the one-based edges of this ring to measure for the net face area. One wall per segment of its location line; up to the next level, or `height` mm tall (unconnected), or up \
         to `top_level`, `top_offset` mm above it (0; negative, below it; the top must stay above the base). `arc`: degrees each turns from its start to its end, counter-clockwise (180, a half circle bulging to \
         its right). `slant`: degrees its faces lean from upright about its location line at its base, \
         toward its exterior positive, up to 60 either way; a curtain wall's grid leans with it. `location`: the line \
         positioned `reference_offset` mm to the left of the points (default 0, negative to the right): centre (the default), core-centre, exterior-finish, \
         interior-finish, exterior-core or interior-core; its exterior side is to the left of its start to its end, so walls \
         drawn clockwise face out. `attach_top`, `attach_base`: a roof or floor its top follows from below, or its base stands \
         on. `room_bounding`: false for a wall rooms run past (a low wall, a balustrade); true, the default, bounds them. \
         `room_area`: how this wall measures a room when the project measures rooms by wall (centre or finish); left out, it \
         follows the project's last centre/finish setting",
        wall,
    )
    .menu("Architecture > Wall"),
    edit(
        "door",
        ui_msg!("Door"),
        "{at: [x,y] | wall: id, offset?, sill?, sill_anchor?: {level, offset}, frame_offset?, type? | object?, variant?, values?, level?, mark?, flip_facing?, flip_hand?, slanted?, merge_cut?, surround?} in the wall under `at`, \
         or in `wall` centred `offset` mm from its start; without `level`, prefer the lowest level at or above elevation 0 \
         whose plan cuts a wall there, then the highest below 0; with `object`, choose its `variant` (the first by default), \
         which sizes the opening and draws the door; an explicit `level` different from the wall's places it at that \
         level's elevation, otherwise at the wall's base. `sill` raises its threshold from there. `sill_anchor` fixes the threshold relative to a level in mm. Extended inserts only cut the part that intersects this wall. In a slanted \
         wall it stands upright unless `slanted`, when it leans with the wall. `merge_cut` permits an overlapping cut in the same wall. `surround`: an opening surround of its own (\"\", none) in place of its type's, see `opening_surround`",
        door,
    )
    .menu("Architecture > Door"),
    edit(
        "window",
        ui_msg!("Window"),
        "{at: [x,y] | wall: id, offset?, sill?, sill_anchor?: {level, offset}, frame_offset?, type? | object?, variant?, values?, level?, mark?, flip_facing?, slanted?, merge_cut?, surround?} like door; `sill` defaults to the \
         type's (an object's `Sill Height`) and must be under the wall's top. The head may rise above it \
         (the wall is cut up to its top)",
        window,
    )
    .menu("Architecture > Window"),
    edit(
        "floor",
        ui_msg!("Floor"),
        "{boundary?: [[x,y],…], openings?: [[[x,y],…],…] | sketch?: [[[x,y],[x,y]],…], level?, type?, offset?, slope?, arrow?: \
         [[x,y],[x,y]], structural?, outline?: \"centre\" | \"exterior-finish\" | \"interior-finish\" | \"exterior-core\" | \
         \"interior-core\", outline_offset?} a slab (a structural one with `structural`), its top at \
         the level, or `offset` mm above it, open through `openings` (holes inside it, apart); no boundary = the outline of the \
         level's walls along their centre lines, or along `outline`'s face, `outline_offset` mm out from it (a positive offset \
         moves the line away from the wall, so `interior-core` is the floor inside the finish faces and `interior-finish` is \
         smaller still), open over each loop of them standing free inside, joined to none of the outer ones and with no room \
         in it (a courtyard); a core outline needs every wall of the level to have a structural layer, and says which wall has \
         none. Give `boundary` or `outline`, not both. Sloped: its top rises `slope` degrees (negative, falls) along \
         the slope arrow, from its tail, where it's at the offset, toward its head. Its top's model pattern starts at \
         `pattern_origin` and turns by `pattern_angle` (see modify). An outline, and each opening, is simple: \
         no edge across another or along it, none ending part way along one, no spike or keyhole slit (`ceiling`, `roof` \
         and `shaft` too, and `modify`, `move` and `edit_boundary` of any of them: they are refused, saying which edges); a \
         file that has one still opens, and works until a command changes its outline",
        floor,
    )
    .menu("Architecture > Floor"),
    edit(
        "ceiling",
        ui_msg!("Ceiling"),
        "{point: [x,y] | boundary: [[x,y],…], openings?: [[[x,y],…],…] | sketch: [[[x,y],[x,y]],…], level?, type?, offset?} a ceiling, its underside \
         `offset` mm (2600) above the level, open through `openings` (holes inside it, apart): in the room around `point`, out \
         to its walls' faces and round the walls standing inside it, or along `boundary`. Reflected ceiling plans show it",
        ceiling,
    )
    .menu("Architecture > Ceiling"),
    other(
        "sketch",
        ui_msg!("Sketch"),
        "{lines: [[[x,y],[x,y]],…] | wall: id|guid, face: \"centre\" | \"exterior-finish\" | \"interior-finish\" | \
         \"exterior-core\" | \"interior-core\", offset?: mm} solves a sketch without making anything, as Finish Edit Mode \
         does: lines in any order, either way round, joined end to end (within 1 mm) into closed loops; a loop inside no \
         other (or inside a hole) an outline, counter-clockwise, one inside an outline a hole in it, clockwise. Gives each \
         region's `outline`, `holes` and `area_m2`, or every problem with the lines it's about (numbered from 0): ends no \
         other line meets, lines that intersect or overlap (a line too: a polyline round a bow tie crosses itself), three \
         or more lines at a point. With `wall`, gives that wall's line on `face`, `offset` mm from it, instead: the line \
         Pick Walls would place; a core face of a wall with no core falls back to its finish face. A sketch is solved as \
         the straight pieces its lines are drawn with (an arc, a circle or a curve is cut into chords, a circle into up to \
         8,193): past 200,000 of them, or when they lie so close together that telling which cross takes more than six \
         million steps, it is refused at once. `sketch` on floor, ceiling, roof and shaft, and edit_boundary, take the same \
         lines for one outline and its holes",
        sketch_lines,
    ),
    edit(
        "shaft",
        ui_msg!("Shaft Opening"),
        "{boundary: [[x,y],…], openings?: [[[x,y],…],…] | sketch: [[[x,y],[x,y]],…], level?, top_level?, height?, base_offset?} a hole through the \
         floors, ceilings and roofs it passes through, from `base_offset` above the level up to the next level, or `height` \
         mm, or up to `top_level`, open there through `openings` (holes inside it, apart)",
        shaft,
    )
    .menu("Architecture > Shaft"),
    edit(
        "edit_boundary",
        ui_msg!("Edit Boundary"),
        "{id, sketch?: [[[x,y],[x,y]],…]} redraws a floor's, a ceiling's, a roof's footprint's or a shaft's outline and its \
         holes (a floor's or a ceiling's openings, a roof's courtyards; a shaft has none) as a sketch, all at once (see \
         `sketch`); a roof's gable edges stay gables where the new footprint has the same edge. Roof lines may carry \
         `slope` (degrees, 0 inherits) and `defines_slope` (false upright, true sloping); explicit choices override the \
         old gable choice. Without `sketch`, gives these choices with the \
         outline and holes it has now, as the lines to edit. The line a Pick Walls placed in the window's sketch remembers its \
         wall and face while that sketch is open, never in the project: a command gives every line by its coordinates, and \
         `floor`'s `outline` takes their place. The outline must be simple, as `floor` says; a line that \
         crosses itself is found as two that cross are. A framing system's contour is one simple polygon with holes in it, and \
         drawing it again lays its `auto/` members again inside it, as its plan grips do. A shell's outer loop is its \
         `outline` and the loops in it its `holes`, cut plumb through it; its own edge drawn again is no outline",
        edit_boundary,
    ),
    edit(
        "room_finish",
        ui_msg!("Room Finish"),
        "{id, part?: floor|ceiling, action: disconnect|regenerate} a room's own floor or ceiling, the one its type makes for it \
         (`type {category: room, floor, ceiling}`) and keeps along its boundary at the walls' faces. `id` is the room (then \
         `part` says which) or the floor or the ceiling itself. `disconnect` lets it go: it stays as it is, an ordinary floor \
         or ceiling that can be edited freely, and nothing connects it again. `regenerate` makes a new one for a room whose \
         own was disconnected or deleted. While connected, its outline, level, type and offset are the room's: `edit_boundary` \
         and `modify` of those are refused, and moved, it is put back. `elements` gives a room's `floor` and `ceiling` \
         ({connected: guid}, or disconnected) and a connected floor's or ceiling's `room`",
        room_finish,
    ),
    edit(
        "edit_shape",
        ui_msg!("Modify Sub Elements"),
        "{id, points?: [{at: [x,y], z, id?}, …], lines?: [{a: [x,y], b: [x,y], id?}, …], absolute?} gives a floor's top, or a \
         flat roof's by footprint (its underside following), its shape anew, all at once: points `z` mm above (negative, below) where its top would be without them (with `absolute`, \
         at that elevation), and split lines it folds along, between which it's flat triangles, merged where neighbours lie \
         in one plane: falls to drains, ridges, valleys. Its outline's and openings' corners stay at 0 unless a point is \
         there; a line's end that is no point and no corner becomes a point at the height the top has there. Sent back with \
         its `id`, a point or a line keeps it. A shaped floor has no slope arrow, a shaped roof no `slope`. Without `points` or `lines`, gives the \
         shape: its points and lines with their ids, its corners at their heights, how many planes (`faces`) and its top's \
         lowest and highest (`top`, mm above zero)",
        edit_shape,
    ),
    edit(
        "add_point",
        ui_msg!("Add Point"),
        "{id, at: [x,y], z?, absolute?, offset?} a point on a floor's or flat roof's top: `offset` mm over the top as it is \
         there now, or `z` mm above where it would be without its shape (with `absolute`, at that \
         elevation); with neither, at the height the top has there now. Within a millimetre of a point it has, sets that \
         one's height",
        add_point,
    ),
    edit(
        "add_split_line",
        ui_msg!("Add Split Line"),
        "{id, a: [x,y], b: [x,y]} a line a floor's or flat roof's top folds along; an end that is no point of its shape and no corner of its \
         outline or an opening becomes a point, at the height the top has there now",
        add_split_line,
    ),
    edit(
        "reset_shape",
        ui_msg!("Reset Shape"),
        "{id} takes a floor's or roof's points and split lines all off: it's flat at its offset again",
        reset_shape,
    ),
    edit(
        "falls",
        ui_msg!("Falls"),
        "{id, drains: [[x,y], …], fall: 1.5, ridges?: [[[x,y], [x,y]], …]} gives a floor's or flat roof's top falls to its \
         drains, at no less than `fall` %: `ridges` (each from the outline, an opening or another ridge to another) split it \
         into parts, each needing a drain; in a part each drain takes what is nearest it, a ridge runs at the top's height \
         where two meet, a valley runs from each drain to each corner of its part (round an opening's corners, which lie on \
         the drain's cone, where it can't see straight), and each drain goes down as far as `fall` takes its farthest corner. \
         Its shape is given anew (points and split lines, as `edit_shape` would); the reply gives each drain's depth, how many \
         planes (`faces`) and its top's lowest and highest. Refused, saying why and where: a corner a drain can reach only \
         over the outline or a ridge, or a plane that can't fall as asked to a drain",
        falls,
    ),
    edit(
        "mass",
        ui_msg!("Mass"),
        "{boundary: [[x,y],…], level?, top_level?, height?, base_offset?, top?: [[x,y],…], lean?: [dx,dy], name?} a mass, a \
         conceptual volume: the footprint extruded from `base_offset` above the level up to the next level, or `height` mm, or up \
         to `top_level`. With `top`, an outline of as many points as the footprint (twin for twin, running the same way round), \
         it is lofted straight from the footprint to it; `lean` makes one by moving the footprint sideways by [dx, dy] for its \
         top, a sloped mass. Drawn dashed in plans and sections (the outline at the height they cut it, between the two when \
         lofted), a see-through solid in 3D; its own category, `mass`, which views may hide. Its areas and volumes, per level \
         too, are those of the cross sections between its outlines, exactly. Make \
         floors from it with `mass_floors`, walls, a floor and a roof from its faces with `wall_by_face`, `floor_by_face` \
         and `roof_by_face`",
        mass,
    ),
    edit(
        "mass_floors",
        ui_msg!("Mass Floors"),
        "{mass?, type?, prune?} a floor of the footprint at each level the mass crosses, from the one at its base up to, not \
         including, the one at its top; every mass when no `mass`. The floors it makes hold their mass and level (`Mass Floor`), \
         so a second run makes no second floor: it gives the ones there the mass's footprint now (and the `type` if given), \
         and lists in `stale` those on a level the mass no longer crosses, which `prune` deletes. The reply has `ids` (every \
         floor of the mass), `made`, `updated`, `stale` and `removed`. `schedule {category: massfloors}` lists each mass's \
         floor area and volume on each level",
        mass_floors,
    ),
    edit(
        "wall_by_face",
        ui_msg!("Wall by Face"),
        "{mass, faces?: [edge, …], type?, location?} a wall on each edge of the mass's footprint (numbered from its first \
         point), or the `faces` given, as tall as the mass; its exterior finish on the edge, facing out (`location` changes \
         that line). Ordinary walls from then on",
        wall_by_face,
    ),
    edit(
        "curtain_part",
        ui_msg!("Curtain Part"),
        "{wall, part: panel|vertical|horizontal|corner|edge, column, row | parts: [{part, column, row}, …], type: name|null | reset: true} \
         gives one part of a curtain wall, or several in one step, another type, or with null none at all, or with `reset` what its \
         pattern says. A `corner` is the corner mullion at the wall's start (column 0) or end (1), row 0, on the wall that holds it; \
         with none, the walls take their borders there. An `edge` is the border mullion along an edge of a wall with a profile or an \
         attached top or base: column its ring (0 the outline, then each hole), row the edge from the ring's first point. \
         `curtain_parts` lists where they are. Returns the edit's `id`",
        curtain_part,
    ),
    edit(
        "curtain_grid",
        ui_msg!("Curtain Grid"),
        "{wall, way: vertical|horizontal, at | line, at | line, reset: true} adds a grid line to one curtain wall, `at` mm along it \
         from its start or up from its base; with the mullion of the pattern's A1. Or moves `line`, a grid's column or row as \
         `curtain_parts` lists it, to `at`. A grid added or moved is `manual`, and stays when the pattern changes, which moves all the \
         `auto` ones. `reset` takes a manual grid off: one moved goes back to its pattern's place. Returns its `line`, `id` and `guid`",
        curtain_grid,
    ),
    edit(
        "curtain_segment",
        ui_msg!("Add/Remove Segments"),
        "{wall, parts: [{part: vertical|horizontal, column, row}, …] | part, column, row, restore?: true} takes segments of a curtain \
         wall's grid lines off: a segment is the stretch of a line beside one cell, named as `curtain_parts` \
         names the mullion on it. The cells either side make one panel, of the first cell's type, and its mullion goes. A merge must be a \
         rectangle, and what's left inside one goes too; a border can't go, nor a line beside a wall standing in a cell. `restore` puts \
         back the whole line through the merged panel, leaving two. Returns the wall's `removed`",
        curtain_segment,
    ),
    other(
        "curtain_parts",
        ui_msg!("Curtain Parts"),
        "{wall} a curtain wall's parts (part, column, row, type, size, centre, turn), its `grids` (way, line, at, kind: auto|manual), \
         its `edits`, the `walls` in its cells and the segments `removed` from its grid lines",
        curtain_parts,
    ),
    edit(
        "curtain_panel_wall",
        ui_msg!("Replace Panel with Wall"),
        "{wall, column, row, type?} a real wall of a plain type in place of a panel, which hosts doors and windows. It stays \
         fitted to its cell (a merged panel's whole, named by any of its cells), joins nothing and bounds no room; delete it to have the panel back. If its cell goes from the \
         wall it goes too, with a `warning`, and the command is refused if it holds anything. Returns its `id`",
        curtain_panel_wall,
    ),
    edit(
        "floor_by_face",
        ui_msg!("Floor by Face"),
        "{mass, type?} a floor on the mass's top face: its top at the mass's top level, or `height` over its base. An ordinary \
         floor from then on",
        floor_by_face,
    ),
    edit(
        "roof_by_face",
        ui_msg!("Roof by Face"),
        "{mass, type?, slope?, overhang?} a roof on the mass's top face, flat unless it has a `slope` (degrees), over the mass's \
         top level or `height` over its base. An ordinary roof from then on",
        roof_by_face,
    ),
    edit(
        "building_shell",
        ui_msg!("Building Shell"),
        "{ids: [mass, …], storeys?, storey_height?, walls?, floors?, roof?, doors?, shape?, angle?, height?, orientation?} the outer \
         walls, the floors at each storey and the roof of each mass, as OpenStreetMap's Simple 3D Buildings describe a \
         building: a wall on each plumb edge of the footprint; a floor at the base and over each storey (`storeys` of them, \
         else the mass's `OSM Levels`, else its height over `storey_height`, 3000 mm; they are spaced `storey_height` apart, \
         else the facade's height over their number); and a roof on top of the walls, `shape` flat, hipped, pyramidal or gabled \
         (else the mass's `OSM Roof Shape`; other shapes are made flat and said in `notes`), its slope `angle` degrees, else \
         what makes it `height` mm tall (else `OSM Roof Angle`, `OSM Roof Height`), else 30; a gabled one has its ridge along \
         the footprint's longer side, or across it with `orientation: \"across\"`, and the walls at its upright ends rise to it; \
         and a door where the mass's `OSM Entrances` says OpenStreetMap maps an entrance, of the project's door type nearest its \
         width. `walls`, `floors`, `roof`, `doors` (all true) leave one out. Up to 200 masses at a time, in one step; one that has walls, floors or a roof made by face already is \
         skipped (`update_by_face` makes them follow the mass). Ordinary elements from then on, marked as the by-face ones are",
        building_shell,
    ),
    edit(
        "fetch_osm",
        ui_msg!("Fetch OpenStreetMap"),
        "{bbox? | radius?, level?, level_height?, default_height?, parts?, entrances?, detail?, replace?} fetches the buildings of an \
         area from OpenStreetMap (Overpass) and makes them as `import_osm` does: `bbox` [south, west, north, east] degrees, or \
         `radius` metres each way round the project's origin (1000 by default); at most 25 km². The project's site must have a \
         map system and a place (`location` with `crs`, `latitude` and `longitude`). Needs a build with network access (the desktop app has it); without one, fetch the Overpass JSON elsewhere and \
         give it to `import_osm` as `data`. The reply is `import_osm`'s, with `fetched` (the box, its area, the bytes, and whether they \
         came from the cache) and the credit OpenStreetMap's licence asks for",
        fetch_osm,
    ),
    edit_files(
        "import_osm",
        ui_msg!("Import OpenStreetMap"),
        "{path | data, bbox?, level?, level_height?, default_height?, parts?, entrances?, detail?, replace?} brings the buildings of an \
         OpenStreetMap file in as masses on the ground: `path` (relative to the project's folder) or `data` (the text, or Overpass's \
         JSON itself) of Overpass JSON (`[out:json]`, with `out geom;` or with `out body; >; out skel qt;`) or OSM XML. The project \
         's site must have a map system and a place first (`location` with `crs`, `latitude` and `longitude`). A mass for each closed way and multipolygon tagged `building`, from `height` (\"12\", \
         \"12 m\", \"40 ft\"), else `building:levels` times `level_height` (3000 mm), else `default_height` (6000 mm); `min_height` \
         or `building:min_level` lifts it off the ground; `building:part`s (and `man_made=column`s) come as masses of their own and an \
         outline they cover is left out (`parts: false` keeps outlines only); `roof:*` tags are kept for the shell. `bbox` [south, west, north, east] \
         degrees keeps only buildings with a corner in it. Each stands at `level`'s elevation, so a building stays where the \
         level is. A building with courtyards is cut into masses that \
         leave them open. Entrances, doors and exits (`entrances`, true) are kept on the building they lie on, as `OSM Entrances`. Each keeps its `OSM Id` (way/123), `OSM Building`, `OSM Name` and `OSM Levels` as parameters; with `replace` (by \
         default) importing again updates a mass in place, keeping its id, and what you added to it. `detail` [\"way/123\", …] (up \
         to 200) also makes the shell of those masses (`building_shell`). Reports what was made, updated and skipped, and why. Data \
         (c) OpenStreetMap contributors, under the ODbL",
        import_osm,
        Files::Read,
    ),
    edit(
        "update_by_face",
        ui_msg!("Update to Face"),
        "{mass?, ids?} rebuilds what `wall_by_face`, `floor_by_face` and `roof_by_face` made from the mass as it is now: \
         the walls on its edges, as tall as it is, a floor and a roof on its top face. The ones of `mass`, or the \
         `ids` given, or every one in the project; what was done to them since (their type, a roof's slope) stays. A face that \
         is gone (a footprint with fewer corners) refuses the lot and says which; a deleted mass's are ordinary elements. \
         The reply has `updated` and `unchanged`",
        update_by_face,
    ),
    edit(
        "show_mass",
        ui_msg!("Show Mass"),
        "{view?, show?} hides the masses in a view if it shows them, shows them if it hides them (or as `show`, a yes or no, \
         says): the `mass` category of `graphics {hide|show}`, in one step. The reply has `shown` and `hidden`, the categories \
         the view hides",
        show_mass,
    ),
    edit(
        "room",
        ui_msg!("Room"),
        "{point: [x,y], level?, type?, name?, number?, top_level?, limit_offset?, base_offset?, frozen?} bounded by the walls and the \
         room separation lines around the point (walls the level's `computation_height` cuts; separation lines whatever their \
         height). Placed where nothing encloses it, or in a space another room has (two rooms can't share one; the first \
         keeps it), it is placed unbounded, a 1000 mm square, and the reply has a `warning`. Its height runs from \
         `base_offset` mm over its level (0) up to `limit_offset` mm over its upper limit `top_level` (null: Not Bounded, \
         over its own level). Unless given, 300 mm under the level above (`top_level` that level, `limit_offset` -300), or \
         with none above, not bounded and 2500 mm tall. `elements` gives its `unbounded_height` and `volume_m3`, its area \
         times that height. \
         `frozen` (a yes or no; also `modify {id, frozen}`) keeps the boundary the room has now: it keeps its size whatever \
         the walls do, and the walls are never searched for it again, which saves time in a project of many rooms. Unfrozen, \
         it follows the walls again. Only an enclosed room can be frozen",
        room,
    )
    .menu("Architecture > Room"),
    edit(
        "property_line",
        ui_msg!("Property Line"),
        "{points: [[x,y],…] | sketch: lines as a floor's, name?, level?} a named closed property boundary (mm), on the lowest \
         level unless given; a sketch is solved into one ring, as Massing > Property Line draws it. \
         A repeated closing point is accepted. The outline must be simple, without crossings, spikes or repeated corners. \
         Plans draw a dash-dot boundary with its name and area. `elements` gives area_m2, perimeter_m and segments \
         (length in mm, bearing in survey quadrants, azimuth clockwise from north: the map's, turned by the georeference's \
         `rotation`; without one, the project's +y). Schedules list name, area and perimeter. \
         IFC writes closed curves in the site's FootPrint. Returns id, name, area_m2",
        property_line,
    ),
    edit(
        "scope_box",
        ui_msg!("Scope Box"),
        "{min: [x,y], max: [x,y], rotation?, name?, bottom?, top?} a named scope box: always a \
         rectangle in plan, the one from corner `min` to corner `max` turned `rotation` degrees counter-clockwise about its \
         middle, standing from elevation `bottom` to `top` (mm; 1000 under the lowest level and 4000 over the highest unless \
         given), so its faces stand square to one another; it has no sketch (`edit_boundary` refuses it), and `modify \
         {outline}` takes only a rectangle's four corners. Its name is unique among scope boxes (`Scope Box 1`, … unless \
         given). Put grids and levels on it with `modify {ids, scope_box: id}`: a grid then runs where its line crosses the \
         outline and a level over the box's plan bounds; each has `start_offset` and `end_offset` (mm, 0 by default: \
         exactly at the boundary; positive past it, negative inside; a level's start is its south-west corner, its end the \
         north-east), and `scope_box: null` lets it go. A level must stand between the box's heights, and a grid must cross \
         it. Crop views to it: a plan with `modify {id: plan view, scope_box}` (a level's own plan: `view_scope_box`), \
         which on a turned box turns with it, the box upright on screen; a section or an elevation with `scope_box`, its line \
         square to the box's sides (along or across), cropped to as far as the box spans and to its heights, and turned with \
         the box when the box turns; a 3D view with `scope_box` (its section box: the box's plan bounds and heights). Every \
         datum and view on a box follows it after every command: `move`, `rotate`, `mirror`, `copy`, `align` (an edge \
         aligned to a parallel line moves that edge alone), `modify {outline, bottom, top}` and `scope_box_edge` all take \
         them along. Plans draw it while their level is between its heights, unless `hidden_in` lists the view; `shown_in` \
         lists views that draw it anyway (`modify`); 3D views draw its twelve edges, in the colour, weight and dash \
         Visibility/Graphics gives the Scope Boxes category, which hides every one. `elements` gives bounds, area_m2, turn \
         (degrees), edges (numbered for `scope_box_edge`) and followed_by. Deleting it lets what followed it go, keeping \
         their extents. Returns id, name, bounds",
        crate::scope_box::command,
    )
    .menu("View > Scope Box"),
    edit(
        "scope_box_edge",
        ui_msg!("Scope Box Edge"),
        "{id, edge, offset? | to?: [x,y]} moves edge `edge` of scope box `id` (edge k runs from outline corner k to the \
         next; `elements` lists them) square to itself, `offset` mm out of the box (negative: in), or out to the line \
         through point `to`. The edges either side keep their lines, so a rectangle stays one, turned or not. What is on \
         the box follows. Returns id, edge, offset, bounds",
        crate::scope_box::edge_command,
    ),
    edit(
        "shell",
        ui_msg!("Shell"),
        "{profile: {points: [[x,z],…], arcs?: [degrees, …]}, sweep?, at?: [x,y], type?, level?, offset?, angle?, tilt?, roll?, \
         flip?, edge?, edge_angle?, segments?, outline?, holes?, solid_cuts?} a shell: a surface its `profile` sweeps, and \
         the layers of its `type` laid on it. The profile is drawn in the shell's own upright plane, x to the right and z \
         up from `at` (0,0) and `offset` mm (0) over the level; `arcs` are the degrees each piece turns, counter-clockwise \
         positive (0 straight); its last point on its first closes it. `sweep` is one of {kind: extruded, along: [x,y,z]} \
         (moved along that line, mm; [0,1000,0] by default), {kind: revolved, turn} (about its own z, `turn` degrees \
         counter-clockwise, 360 closed) and {kind: ruled, second: {points, arcs?}, sheet: {at: [x,y,z], angle?, tilt?}} \
         (joined by straight lines to a second profile on that plane, tilt 90 upright). `roll`, `tilt` and `angle` turn it \
         about its own y, its own x and the vertical, in that order, degrees. The body lies to the left of the profile as it \
         is drawn, `flip` to its right. `edge` cuts its ends and holes `perpendicular` to the surface (by default), \
         `vertical` or `custom`, at `edge_angle` (15 to 165). `segments` is the panels of a whole turn (12 to 256; smooth \
         unless given). `outline` is what it keeps and `holes` what is cut out of it, each {sheet?: {at?, angle?, tilt?}, \
         path: {points, arcs?}}: a closed line on a plane in the shell's own axes (flat at its origin unless `sheet` says), \
         passing through it square to that plane. `solid_cuts` are elements cut out of it. `modify` takes the same fields, \
         each whole. Returns id, sweep, area_m2 (its reference surface), volume_m3, thickness, bottom and top",
        shell,
    ),
    edit(
        "morph",
        ui_msg!("Morph"),
        "{boundary?: [[x,y],…], holes?: [[[x,y],…],…], height?, profile?: [[x,z],…], turn?, axis?: [[x,y],[x,y]], segments?, closed?, body?, triangles?, \
         at?: [x,y], angle?, level?, offset?, material?, surface?, shadow?, solid_cuts?} a morph: a body of any shape, made of \
         flat faces, that `edit_morph` then edits by its faces, edges and points. Give one of: `boundary`, an outline in plan \
         less `holes`, raised by `height` mm (below zero, down; 0, a flat face); `profile`, points [how far from the axis, how \
         high] turned `turn` degrees (360) about the upright axis at `at`, in `segments` panels a whole turn (36), `closed` for \
         a ring, or, with `axis`, a line of the plan, points [x,y] of the plan on one side of it, turned about that line; `body`, {points: [[x,y,z],…], faces: [{ring: [point numbers, counter-clockwise from outside], holes?, \
         finish?}], edges?: [{ends: [a,b], kind: soft | hidden}]} in its own axes; or `triangles`, [[[x,y,z],[x,y,z],[x,y,z]],…], \
         those in one plane made one face. Its own axes start `at` (a boundary's first point, else 0,0), turned `angle` \
         degrees, `offset` mm over the level. `material` is its building material, which a cut shows; `surface` a material \
         all its faces show in place of its material's, but for a face with a `finish` of its own; `shadow` {cast, receive}. \
         A body that closes is a solid; one that doesn't is a skin, with an area and no volume. `modify` changes `at`, \
         `angle`, `offset`, `level`, `material`, `surface`, `shadow` and `solid_cuts`. Returns id, faces, edges, points (how \
         many), solid, area_m2, volume_m3, bottom and top",
        morph,
    )
    .menu("Design > Morph"),
    edit(
        "morph_from",
        ui_msg!("Convert Selection to Morph"),
        "{ids, keep?} makes a morph of each element `ids` names (walls, slabs, roofs, columns, beams, objects, …): its body as \
         it is, cut by its openings, its pieces joined into one solid, each face in the material it shows. The elements \
         go, unless `keep`; what stood in or on one goes with it. Returns the morphs' `ids`",
        morph_from,
    )
    .menu("Design > Morph"),
    edit(
        "edit_morph",
        ui_msg!("Edit Morph"),
        "{id, action, …} edits a morph's body. Faces, edges ([a,b], the two points they join) and points are numbered as \
         `morph_body` lists them, which an edit may change: read it again after each. Places are [x,y,z] in the model, mm. \
         `action` is one of: push {face, by} (out along its normal, or in below 0, through to the other side leaves an \
         opening); tube {face, path: [places]} (the face carried along a line that starts on it); bulge {face, by, segments?} \
         (a dome); offset {face, by} (all its edges out in its plane); divide {face, line: [places], closed?} (parted along a \
         line from edge to edge, or by a closed one inside it); finish {faces, material} (their own surface; null for the \
         morph's); move {faces?, edges?, points?, by: [dx,dy,dz]}; add_node {edge, at}; curve {edge, at, segments?} (an arc \
         through `at`); fillet {edges?, by, segments?} (rounded to a radius `by`; `segments` 1 for a chamfer; all edges \
         unless said); edges {edges?, kind: hard | soft | hidden}; smooth {angle?} (every edge that turns less, 20° unless \
         said, soft); stretch {at, scale: [x,y,z]} (along its own axes about a place); remove {faces?, points?}; cover (a face \
         over each opening); solidify (its faces turned out, its openings covered); merge (faces in one plane made one); \
         combine {with: ids, operation: union | subtract | intersect, keep?} (with other elements, which go unless `keep`); \
         replace {body}. Returns what `morph` does",
        edit_morph,
    )
    .menu("Design > Modify Morph"),
    other(
        "morph_body",
        ui_msg!("Morph Body"),
        "{id} a morph's `points` [x,y,z] in the model, its `faces` {points, holes, normal, area_m2, finish}, each ring \
         counter-clockwise from outside, and its `edges` {points: [a,b], faces, kind}, numbered in their order as `edit_morph` \
         takes them; and whether it is `solid`",
        morph_body,
    ),
    edit(
        "toposolid",
        ui_msg!("Toposolid"),
        "{type?, boundary?: [[x,y],…], sketch?: […], points?: [[x,y,z],…], level?, offset?, interval?, name?} a solid \
         topographic element: its boundary in plan, as `sketch` (the Editor's lines, solved into one \
         ring as a floor's are) or `boundary`, its `type` (the layers it is made of, and so how thick it is), \
         its top `offset` mm over its level (0). `points` are survey points, their z in project coordinates, stored above \
         the flat top; the top is shaped by them and by split lines as a floor's, so `add_point`, `edit_shape`, \
         `add_split_line` and `reset_shape` take it. `interval` is the mm between the contour lines plans draw (1000; 0 \
         for none). Its type's top material's surface pattern lies over the whole top from `pattern_origin` and turned by \
         `pattern_angle`, as a floor's (`modify` sets both). Returns id, name, area_m2, volume_m3, thickness, top and bottom",
        toposolid,
    ),
    other(
        "contours",
        ui_msg!("Contours"),
        "{id} a toposolid's contour lines: at each multiple of its `interval` between its top's lowest and highest, the \
         segments where its top crosses that height (mm, in the project's z). Returns `levels`, each with its `z` and its \
         `lines` [[x,y],[x,y]]",
        contours,
    ),
    edit(
        "room_separator",
        ui_msg!("Room Separator"),
        "{points: [[x,y],…], level?, closed?} room separation lines along `points`, one per segment (`closed` joins the last \
         to the first): they bound rooms as walls do, to split an open space (a living room and its corridor) into rooms, \
         and are nothing else, with no solid, no cut and no area. Returns their ids",
        room_separator,
    ),
    edit(
        "rebar",
        ui_msg!("Rebar"),
        "{points: [[x,y,z],…], diameter, host?, grade?, layer?, closed?, count?, step?, level?} a reinforcing bar bent along `points` \
         (mm; z over the level), `diameter` mm thick (3 to 100), of steel `grade` (CA-50 unless told). `host` is the beam, \
         column, footing or floor it reinforces (the level is then its level) and it goes with; `closed` joins the last point \
         to the first, a hoop. With `count` bars (up to 1000), each is `step` [dx,dy,dz] from the last: a layer of bars, or \
         hoops along a beam. Returns their ids. Its schedule lists \
         Grade, Diameter, Length and Weight (kg, of steel at 7850 kg/m³), and a grouped one is a bar schedule",
        rebar_bars,
    ),
    edit(
        "reinforce",
        ui_msg!("Reinforce"),
        "{host | hosts: [id, …], preset?, cover?, grade?, grade_stirrup?, clearance?, …} bars by rules for a beam, a column, a footing or a floor: the engineer \
         says how many, how thick and how far apart (no standard's number sets them) and it lays them inside the cover and checks \
         that they fit, saying what to change. All: `cover` (mm: one number, or {top, bottom, sides}, top and bottom the faces of a \
         beam, a footing or a floor and the ends of a column; else the host's Cobrimento or ConcreteCover parameter), `grade` \
         (CA-50), `grade_stirrup` (the stirrups' and ties'), `clearance` (least mm between bars; their thickness, at least 20, \
         unless told). A spacing is the most between bars: they are spread evenly, so the last is where the first is from the \
         other end. Beam: `bottom` and `top` {count, diameter, hook?} (`hook`, the straight leg in mm turned up from the bottom bars and down from the top ones at both ends, or {start, end}); `bottom.bent` {count, angle?, top?} bends `count` of the inner bottom bars up at each end (layer `bent`): they run `top` mm along the top face from each end (a fifth of the length unless told), slope down `angle` degrees (15 to 75, 45 unless told) and run along the bottom, and have no hook; `stirrup` {diameter, spacing, ends?: {length, spacing}, hook?} \
         (`ends` closer in the first and last `length` mm; `hook` a tail in mm at the ends); `skin` {diameter, spacing} up each \
         side between the rows; `anchor` {start?, end?} mm the bars run past the ends (0 flush, none a cover short). Column: \
         `bars` {diameter, x?, y?, hook?, jog?} (`hook`, a leg turned into the section at the foot and the top, or {below, above}; `jog` {by, from_top, slope?} steps the bars in `by` mm toward the axis, starting `from_top` mm below the top and running `slope` mm up for each mm across (6 unless told), to leave room for the column above; bars along each face across its width and across its depth, corners counted, \
         2 each; a round column takes `count` instead of x and y, evenly round its circle, with hoops of 24 sides), `stirrup`, `ties` {diameter, hook?} \
         across a rectangular section between bars that are not at a corner (`hook`, a tail in mm at each end), `anchor` {below?, above?}. \
         Footing: `mesh` {x?, y?: {diameter, spacing}, hook?} (hook turns the ends up; a round footing's bars stop at its circle). Floor: `bottom` and \
         `top` {x?, y?: {diameter, spacing}, hook?} (bars along east and north; `hook`, a leg turned up from a bottom mesh and down from a top one), \
         stopping a cover short of its outline and its openings; a sloped floor's bars follow its top, the cover square to it. \
         The bars are `rebar` elements of the host, each on a `layer`; reinforcing again replaces the ones it made and leaves \
         any drawn by hand. `check` \"NBR 6118\" (with `aggressiveness` 1 to 4 for the cover, and `fck` in MPa) or \"EN 1992-1-1\" (with `exposure`, one of X0, XC1 to XC4, XD1 to XD3, XS1 to XS3, for the cover; `fck` and `fyk` in MPa, which its least steel and stirrup ratio need) adds `notes` to the reply where the bars made fall short of that standard's usual limits (cover, bar sizes and spacings, stirrups, least and most steel, and NBR 6118's skin bars): each note starts with the standard and a clause, they are notes, never a refusal, the numbers typed from handbooks and not the standard's text (EN 1992-1-1's are the recommended values, which a National Annex may change), so check one against a copy before relying on it; each standard refuses the other's parameter. `preset` names a `reinforcement_preset` of the host's kind, whose parameters stand for the ones not given here. `hosts` arms each of a list alike (up to 1000, and 20000 bars in all); if one refuses, none is armed, \
         and the refusal names it. Returns ids, count, hosts, removed, weight_kg and notes",
        reinforce_host,
    ),
    Command {
        id: "steel_list",
        label: ui_msg!("Steel List"),
        params: "{level?, ids?, coil_to?, stock_length?, path?} the steel list of the project's bars: each bar's mark (N1, N2, numbered inside its host: bottom \
                 bars first, bars drawn by hand last, bars of one grade, diameter and shape sharing one), its shape (the legs in mm and the angles it turns), \
                 and rows by host and mark with count, length, total length and weight. `level` is a level's name or id and `ids` hosts or bars (a host \
                 stands for its bars; none: the whole project). `coil_to` is the thickest diameter in mm that comes off a coil: its summary line has weight \
                 and count and no stock bars. `stock_length` (mm) adds `stock_bars` to each straight diameter's summary line and notes the pieces longer \
                 than it. `path` writes the rows as a .csv, or an .xlsx workbook for a path ending .xlsx. Reads the project; changes nothing. Returns \
                 rows (host, host_mark, level, mark, grade, diameter, shape, count, length, total_length, weight_kg, bars), summary (per grade and \
                 diameter: form bar or coil, count, total_length, weight_kg, stock_bars), totals and notes. `schedule` with `template` \
                 \"steel_list\" or \"steel_summary\" makes the same as a schedule in the project",
        run: bars::steel_list,
        undoable: false,
        menu: None,
        files: Files::Conditional,
    },
    Command {
        id: "cut_plan",
        label: ui_msg!("Cut Plan"),
        params: "{stock_length, level?, ids?, kerf?, min_offcut?, coil_to?, path?} how many stock bars of `stock_length` mm to buy for the project's bars \
                 and which pieces go in which: each grade and diameter on its own, longest piece first into the stock bar whose free length is the \
                 smallest that holds it (best fit decreasing; it claims no optimum). There is no default `stock_length`: it is a purchase, and the engineer \
                 says it. `kerf` (mm, 0) is what a cut wastes; `min_offcut` (mm, 0) is the shortest leftover worth keeping, which is not counted as waste; \
                 `coil_to` is the thickest diameter in mm that comes off a coil and is not planned in stock bars. `level` and `ids` pick the bars as in \
                 `steel_list`. A piece longer than a stock bar is a note, not a plan: a lap is design. `path` writes the patterns as a .csv or an .xlsx \
                 workbook. Reads the project; changes nothing. Returns diameters (grade, diameter, stock_bars, pieces, used_mm, waste_mm, waste_percent, \
                 bought_kg, used_kg, reusable_offcuts, patterns: count, pieces {host_mark, mark, length, ids}, offcut), coil, totals and notes",
        run: bars::cut_plan,
        undoable: false,
        menu: None,
        files: Files::Conditional,
    },
    Command {
        id: "quantities",
        label: ui_msg!("Quantities"),
        params: "{level?, ids?, by?, categories?, path?} what the project's beams, columns, structural columns, footings, strip footings and floors \
                 come to in concrete (`volume_m3`), formwork (`formwork_m2`) and steel (`rebar_kg`, the bars that name the member as their host, \
                 and `rebar_ratio`, kg per m³ of its concrete): by level, in elevation order, and by category. `level` is a level's name or id \
                 and `ids` are members (none: the whole project); `categories` names some of beam, column, structuralcolumn, footing, stripfooting \
                 and floor. `by` is a project parameter's name: each level and category is split by its value (up to 1,000 values), so \
                 cast-in-place, precast and the rest are told apart. Bars that name no host are a line of their own on their level, so the steel \
                 is the steel list's. The rules are OpenArchiStudio's own and are written in the notes: a beam is counted between its concrete columns' faces \
                 and loses the thickness of a structural floor on each side that floor covers; a column stops at the floor over it; a floor's forms \
                 are its soffit net of what carries it and its free edges. A steel section is weighed under Weight and is not here. `path` writes \
                 the rows as a .csv or an .xlsx workbook. Reads the project; changes nothing. Returns rows (level, category, value with `by`, \
                 count, volume_m3, formwork_m2, rebar_kg, rebar_ratio, formwork_ratio), levels (the same per level, with its id), total and \
                 notes. `schedule` with `template` \"materials_summary\" makes the same, without `by`, as a schedule in the project",
        run: quantities::quantities,
        undoable: false,
        menu: None,
        files: Files::Conditional,
    },
    edit_files(
        "takeoff",
        ui_msg!("Material Takeoff"),
        "{id?, name?, category?, categories?: [wall, floor, roof, ceiling, shell], by?: material|layer|type, waste?: percent, level?, path?} \
         a material takeoff: the layers of the walls, floors, roofs, ceilings and shells of `categories` (none: all of them) in rows, each \
         material's net area (`area_m2`), volume (`volume_m3`) and mass (`mass_kg`, by its density or, for a sheet, its mass per m²) \
         and the measure it is bought in with `waste` percent added (`total`, `unit`). `by` groups them: `material` sums the whole \
         project by material, `layer` by material, thickness and function, `type` by each construction type's layers. `level` counts \
         one level. The area is the element's net surface area from the model (openings and shafts taken out, a slope measured along \
         it), never its plan area; nothing is deducted twice. A layer with no material, a material with no density and an area that \
         can't be worked out are warnings, and their rows hold no quantity rather than a zero. A framed wall, floor or roof adds its \
         studs, joists or rafters as the framing type lays them out: each member's section by its cut length by its plies is timber's \
         volume and mass, and its row has no area. Without `id` or an existing `name` it \
         makes the view, which goes on a sheet with `place` and prints as a schedule; the rows are worked out from the model each time \
         it is drawn, so an edit changes them. `path` writes the rows as a .csv, or an .xlsx workbook for a path ending .xlsx. Returns \
         id, name, categories, by, waste, columns, rows (level, category, type, material, thickness, function, area_m2, volume_m3, \
         mass_kg, waste, total, unit, note, ids), totals and warnings",
        takeoff,
        Files::Conditional,
    ),
    other_files(
        "refresh_takeoff",
        ui_msg!("Refresh Takeoff"),
        "{id?, name?, path?} a material takeoff's rows worked out again from the model, as they stand now: the numbers a takeoff \
         gives, without changing the project (it is always worked out from the model as it is). `path` writes them as a .csv or an \
         .xlsx workbook. Returns the same as `takeoff`",
        refresh_takeoff,
        Files::Conditional,
    ),
    edit(
        "reinforcement_preset",
        ui_msg!("Reinforcement Presets"),
        "{name?, kind?: beam|column|footing|floor, params?, rename?, delete?: true} a named set of the parameters `reinforce` takes for \
         one kind of host (`params`: its `cover`, `grade`, `grade_stirrup`, `clearance` and what its kind takes, and not `host`), kept in \
         the project; `reinforce` with `preset` takes it and lets what is given with it replace its own. Without `name`, lists them. \
         It is not checked against any host until it arms one",
        reinforcement_preset,
    ),
    edit(
        "rebar_detail",
        ui_msg!("Reinforcement Detail"),
        "{host | hosts, stations?, scale?, list?, sheet?, replace?} the detail drawing of reinforced beams, columns, footings and floors \
         (`hosts` up to 1,000): one view for each, named in the project's language, which goes on a sheet and prints with it. It draws a \
         beam's elevation, or a column's standing up, with every set of bars (bars that are copies one step apart: the stirrups of a zone, \
         a row of bottom bars) tagged `N2 7 ø5 c/10 C=118` (mark, count, diameter in mm, spacing where the bars spread across the \
         picture, cut length, in the project's unit), its length and each zone of stirrups dimensioned, a section at each of `stations` \
         (mm along the member, up to 6; none: a beam's the middle of each zone of stirrups, a column's the foot, middle and head of its \
         stirrups) at twice the scale; a footing or a floor is drawn in plan, each set tagged with its spacing, a footing with its \
         section along its first axis under it, and they take no stations. Unless `list` is false, the steel list of the member comes \
         under it with each bar's shape sketched. It is drawn from the member and its bars as they are, so reinforcing it again changes \
         it. `scale` is its 1 : n (50). `sheet` (a number or id) places it there. A member that has a detail keeps it, its name and its \
         place, and takes the values given; `replace` first sets them back to the defaults. A member with no bars is refused: \
         `reinforce` it first. Returns views (id, name, host, scale, stations, list, sets: mark, layer, diameter, grade, count, spacing, \
         length, tag, ids) and, with `sheet`, viewports",
        rebar_detail::rebar_detail,
    ),
    edit(
        "demand_factors",
        ui_msg!("Demand Factors"),
        "{class?, factor?, delete?: true} the project's demand factors by classification: the share (above 0 up to 1) of the load of the \
         circuits of a `class` (lighting, receptacle…, as their devices' connectors name it) that counts in a board's demand load and \
         its panel schedule, on top of each circuit's own `demand_factor`. A class with none counts whole. Without `class`, lists them",
        demand_factors,
    ),
    edit(
        "panel_schedule",
        ui_msg!("Panel Schedule"),
        concat!(
            "{panel: id, name?, template?: branch|list, show_spare?, show_space?, phase_columns?, scale?, notes?} makes the panel schedule \
             (quadro de cargas) of a distribution board: a view that goes on a sheet with `place` and prints with it, listed in the Project \
             Browser and by `inspect`. It has the board's header (system, voltage, phases, mains, level), a row for each of its slots (`Max \
             #1 Pole Breakers`; a circuit takes the slots `number`, `number`+2… for as many poles, each on a phase, A B C repeating every two \
             slots), a spare (a breaker with no device) and a space (a slot no circuit takes) drawn differently, the load by classification \
             (the project's `demand_factors` applied) and by phase (the phases add up to the board's load, the current of a phase its \
             demand over the phase voltage), and `notes`. `template` is the branch panel's two columns or a list; `show_spare` and \
             `show_space` (true) show the rows; `phase_columns` (true) a column for each phase; `scale` (1) how large it comes out. ",
            "{id, ...the same} changes it; {id} alone returns what it says. Edited in the view: {id, circuit: id, description?, breaker?, \
             phase?: A|B|C, demand_factor?, slot?} changes the circuit (`description` its name, `breaker` its rating, `phase` moves it to the \
             first free slots that start on that phase, `slot` to that number) and the totals follow; {id, slot, mark: spare|space, poles?} \
             makes a slot a spare (a breaker with no device) or a space (an empty breaker taken away); one with devices on it is refused. \
             A refusal changes nothing"
        ),
        panel_schedule,
    ),
    edit(
        "print_set",
        ui_msg!("View/Sheet Set"),
        "{name?, views?: [id, GUID, view name or sheet number, …], add?: [...], remove?: [...], rename?, delete?: true} a print set. \
         A named list of views and sheets (plans, sections, elevations, 3D views, schedules and sheets, any mix) printed or \
         exported together, in the order given. `views` gives the whole list. Instead of ids, use \
         {publisher: name, branch?: GUID} for the ordered source selection or one of its branches. `add` and \
         `remove` change it. A view deleted leaves every set. Without `name`, lists the sets, each its views' ids and titles",
        print_set,
    ),
    edit(
        "browser_organization",
        ui_msg!("Browser Organization"),
        "{mode?: \"parameters\" | \"folders\", views?: scheme name or null, sheets?: ..., schedules?: ...} how the Project \
         Browser organizes its three trees. `parameters` groups each \
         tree by the scheme in force for it (`browser_scheme`; null, the default: views and schedules by type, sheets one \
         list); `folders` is by hand (`browser_folder`, `browser_move`), the same for all three. Turned to folders, the grouping \
         in force becomes the folders; turned back to parameters, the folders go and every tree is grouped by its default again \
         (the reply says `reset`). A row no folder holds is at the top of its tree, where a new view lands. Without parameters, \
         the organization: the mode, each tree's scheme and folders (each {id, guid, name, folders, items}), and the schemes",
        crate::browser::run::browser_organization,
    ),
    edit(
        "browser_scheme",
        ui_msg!("Browser Organization Scheme"),
        "{name?, tree?: \"views\" | \"sheets\" | \"schedules\", by?: [field or {by: field, chars?: n}, …], rename?, delete?: true} \
         a named way to group one tree of the Project Browser, outermost first, up to six levels; `chars` groups by a value's \
         first n characters (a sheet number's discipline letter). Views group by type, level, scale, detail, template, phase, \
         sheet or name; sheets by number, name, size, title_block or {field: \"a title block field\"}; schedules by type, \
         category, sheet or name. A new scheme needs `tree`; `browser_organization {views: name}` puts it in force. Deleted, a \
         tree it organized is grouped by its default. Without `name`, lists the schemes",
        crate::browser::run::browser_scheme,
    ),
    edit(
        "master_layout", ui_msg!("Master Layout"),
        "{name, definition?: {size, orientation, title_block, settings?}, previous?, delete?, sheets?: [id]} Shared paper, stamp and drawing placement. Empty name detaches sheets.", master_layout,
    ),
    edit("layout_settings",ui_msg!("Layout Settings"),"{book? | folder?, subset? | sheet?, info?} Set layout numbering, issues and metadata.",layout_settings),
    edit(
        "browser_folder",
        ui_msg!("Browser Folder"),
        "{tree?, name?, in?: folder, folder?: id, GUID or path (\"Plans/Level 1\", with `tree`), rename?, delete?: true} a folder \
         of the Project Browser organized by hand (`browser_organization {mode: \"folders\"}` first): `name` makes one at the top \
         of `tree` or `in` another; `folder` with `rename` renames it, with `delete` takes it away, what it held going up to the \
         folder it was in (a folder of the same name there joins it). Folder names have no `/` and are unique side by side. \
         Without parameters, the organization",
        crate::browser::run::browser_folder,
    ),
    edit(
        "browser_move",
        ui_msg!("Move to Folder"),
        "{views?: [id, GUID, {ceiling: level or plan view}, \"{3D}\", a schedule every project has by name or category, a view's \
         name or a sheet's number, …], folders?: [folder, …], to: folder or null, tree?} puts rows and folders of the Project \
         Browser into folder `to`, or with null at the top of their tree, out of whichever folder held them; a folder takes what \
         is in it along, and never goes into itself. Each stays in its own tree: views, sheets or schedules. For sheets replace \
         to with before or after and a layout to reorder in its subset. Use browser_organization {sort_sheets: number} to reset",
        crate::browser::run::browser_move,
    ),
    edit(
        "publish_set",
        ui_msg!("Publisher"),
        "{name?, folder?, folders?: [{name, entries: [{print_set, format, name?, combine?, options?}]}], overwrite?: true, timings?, rename?, \
         duplicate?, delete?: true} a publishing set, the Publisher's preset: folders that hold print sets (`print_set`), each \
         written as a `format` (an id or an extension from `export_formats`). A print set may be in a folder once for each \
         format. `folder` is where the set is written: beside the project's file unless absolute. A folder's `name` is under \
         it (a `/` nests, none is the destination itself). An entry's `name` is its files' template (the tokens `export` \
         takes, and `{PrintSet}`, `{PublishSet}`, Project Information's fields as `{Project Number}`, `{Client Name}`…, and \
         any project parameter by its name); `combine` names the one file all of the set's views go in (PDF); `options`: \
         {page?, pdf?, quality?, ifc_origin?} as `export` takes them. `folders` gives them all (a new set may have none). \
         Optional `selection` stores the original ordered publisher items and report independently of output folders. \
         `duplicate` makes a copy of `name` called that. A print set deleted leaves every folder. Without `name`, lists the \
         sets. `timings` records completed entry exports, each with folder, print_set, format and time \
         {started_ms, ended_ms, duration_ms}. `publish` writes one",
        publish_set,
    ),
    edit(
        "voltage",
        ui_msg!("Voltage Definitions"),
        "{name?, nominal?, min?, max?, rename?, delete?: true} a voltage of the project's electrical settings, in volts: `nominal`, and the \
         band a device may read within, `min` to `max` (10 per cent either way unless given). Without `name`, lists them. A voltage a \
         distribution system names cannot be deleted; renamed, the systems follow",
        voltage,
    ),
    edit(
        "distribution_system",
        ui_msg!("Distribution Systems"),
        "{name?, phases?: 1|2|3, wires?, l_l?, l_n?, l_g?, ground?, rename?, delete?: true} a distribution system of the project's \
         electrical settings. `wires` counts the line conductors and the neutral, not the protective one (3 phases: 3 or 4). `l_l`, `l_n` \
         and `l_g` name the voltages between two lines, a line and the neutral, and a line and earth (at least one; `l_l` from 2 phases; with 3 \
         phases `l_l` is about 1.73 times `l_n`), each a `voltage` of the project; \"\" takes one away. `ground` is the earthing: TN-S, TN-C, \
         TN-C-S, TT or IT. A voltage the project lacks is refused, and the refusal lists the ones it has. Without `name`, lists them",
        distribution_system,
    ),
    edit(
        "wire_type",
        ui_msg!("Wire Types"),
        "{name?, material?: copper|aluminium, temperature?, insulation?, note?, sizes?: [{section, ampacity, label?}], rename?, delete?: true} \
         a wire type of the project's electrical settings: a conductor's `material`, working `temperature` (°C) and `insulation`, and \
         its table, `sizes`: the `section` of each row in mm² (smallest first, never less than the row before) and the `ampacity` it \
         carries in amperes, with a `label` for how its standard names it (12 AWG). Giving `sizes` replaces the table. `note` says where the \
         ampacities come from. Without `name`, lists them",
        wire_type,
    ),
    edit(
        "panel",
        ui_msg!("Panel"),
        "{id?, distribution?, mains?, slots?, supply_from?} the electrical data of a distribution board, an equipment component: \
         `distribution` one of the project's distribution systems (`distribution_system` lists them), `mains` the main breaker in \
         amperes, `slots` how many single-pole breakers it takes (Max #1 Pole Breakers) and `supply_from` the board that supplies it, \
         by id or GUID: boards make a tree, and a supply loop is refused. What isn't given stays; \"\" takes one away. Without `id`, \
         lists the boards with what each feeds. A board's `12 circuits`, `24 circuits` and `36 circuits` are its size, not its slots",
        panel,
    ),
    edit(
        "coordinates",
        ui_msg!("Coordinates"),
        "{base?: [x,y,z], survey?: [x,y,z], move?: point|system, acquire?: link or CAD id, reset?: true} the project's \
         coordinates. `reset` puts the active location back on the internal origin (shared coordinates the file's own) and both \
         points on it, and pins every link placed by base points or shared coordinates by hand where it stands, so none moves. `acquire` takes \
         the shared coordinates of a link (its id; an OpenArchiStudio project or an IFC file) or of a CAD drawing placed in the \
         project (its coordinates taken for the map's) where it stands now: this project's active \
         location is solved so that the link's origin has the link's map coordinates here and its true north agrees. Without parameters, reports them: the \
         internal origin, the Project Base Point and the Survey Point, each `internal` (the file's own mm, where geometry is) and \
         `shared` (the active location's map coordinates, mm), the `active` location and every location. `base` moves the Project \
         Base Point, the reference elevations and spot coordinates measure from; it moves no geometry. `survey` moves the Survey \
         Point: `move: point` (the default) moves it alone, so the building stays where it is in the world and the point's shared \
         coordinates change; `move: system` carries the shared system with it, so it keeps its shared coordinates and the building \
         moves in the world",
        coordinates,
    ),
    edit(
        "location",
        ui_msg!("Location"),
        "{name?, east?, north?, elevation?, latitude?, longitude?, angle?, scale?, crs?, rename?, activate?: true, delete?: true, \
         shift?: [de, dn, dz]} a named site of the project, one position of the building in the shared coordinates: \
         the Survey Point's shared `east`, `north` and `elevation` (mm), or its `latitude` and `longitude` through the site's map \
         system, the `angle` from project north to true north (degrees, east positive) and the `scale` from ground to grid (1 \
         unless a map projection's; heights are not scaled), and its map system (`crs`, as `georeference` takes it). The active \
         site is the georeference; the others are kept beside it, each where it would put the project. A new one starts as a \
         copy of the active one. `activate` makes it the active one, the georeference. `shift` adds to its east, north and \
         elevation, or to every site's when no `name` is given (the survey says the site is 5 m higher: shift [0, 0, 5000]). The \
         active site can't be deleted. Without `name` or `shift`, lists them",
        location,
    ),
    edit(
        "specify_coordinates",
        ui_msg!("Specify Coordinates at a Point"),
        "{at: [x,y,z] | [x,y], on?, level?, east, north, elevation, angle?} sets the active site so that internal point `at` \
         has the shared coordinates given (mm), turned to `angle` (degrees from project north to true north, east positive) when \
         given. A point picked in plan, `at: [x, y]`, takes its height from `on`, the element picked: a wall's bottom, a floor's, \
         roof's or ceiling's top there; else from `level` (the lowest by default): the top of what stands on it there, else the \
         level",
        specify_coordinates,
    ),
    edit(
        "rotate_project_north",
        ui_msg!("Rotate Project North"),
        "{angle?: degrees, true_north?: true, about?: [x, y]} turns the whole model `angle` degrees counter-clockwise about \
         `about` (default the Project Base Point): every element that has a place in plan, \
         the Project Base Point and the Survey Point, and links placed by hand or by base points; and turns every location's \
         angle back by as much, so nothing moves in the world, only the project's axes. `true_north: true` turns it by the \
         active location's angle, so project north is true north. Returns the `angle` turned and the elements `rotated`",
        rotate_project_north,
    ),
    other(
        "convert_coordinates",
        ui_msg!("Convert Coordinates"),
        "{points: [[x,y,z], …], from: internal|base|shared|wgs84, to: internal|base|shared|wgs84, location?} each point from one \
         frame to another, mm: `internal`, the file's own, where geometry is; `base`, from the Project Base Point; `shared`, the \
         map coordinates of the active site (or of the site `location` names); `wgs84`, [longitude, latitude, elevation mm], \
         through the site's map system (its `crs`, a projected EPSG code). Returns points",
        convert_coordinates,
    ),
    edit(
        "column",
        ui_msg!("Column"),
        "{at: [x,y], type?, angle?, level?, top_level?, top_offset?, height?, base_offset?, attach_top?, attach_base?} a column, \
         its width along `angle` degrees; up to the next level, or `height` mm tall, or up to `top_level` (`top_offset` mm above \
         it). `attach_top`, `attach_base`: a roof or floor (id) its top follows from below, or its base stands on, as a wall's do",
        column,
    )
    .menu("Architecture > Column"),
    edit(
        "structural_column",
        ui_msg!("Structural Column"),
        "{at: [x,y], type?, angle?, level?, top_level?, top_offset?, height?, base_offset?, attach_top?, attach_base?} a column of \
         the structure, as `column` makes one but in its own category with its own types (`type` with category structural column): \
         up to the next level, or `height` mm tall, or up to `top_level`, with `column`'s `top_offset`, `attach_top` and \
         `attach_base`. CL is `column`'s too; on the desktop's Structure tab it is this one",
        structural_column,
    ),
    edit(
        "footing",
        ui_msg!("Isolated Footing"),
        "{at: [x,y], type?, thickness?, offset?, angle?, level?} an isolated (pad) footing, its plan the type's (category \
         footing), `thickness` mm thick (400) with its top `offset` mm over the level (0: at it), so it hangs below",
        footing,
    ),
    edit(
        "beam",
        ui_msg!("Beam"),
        "{points: [[x,y],…], closed?, type?, level?, offset?, end_offset?, rise?, plan_arc?, justify?: top|centre|bottom, system?} signed rise in mm for a vertical arc or plan_arc in degrees counter-clockwise for a single level round beam (up to 180 degrees). A beam for each \
         segment of the points: its section the type's (category beam: `width` across, `depth` deep, or round), its `justify` \
         line (top by default) `offset` mm over the level at its start (0: at the level, so it hangs below) and `end_offset` at \
         its end (the same: level), for a single segment; `system` names the system it belongs to. It slopes up to 75°",
        beam,
    ),
    edit(
        "strip_footing",
        ui_msg!("Wall Footing"),
        "{points: [[x,y],…], closed?, type?, level?, offset?, system?} a continuous footing under a wall for each segment of the \
         points, its section the type's (category stripfooting), its top `offset` mm over the level (0: at it)",
        strip_footing,
    ),
    edit(
        "pipe",
        ui_msg!("Pipe"),
        "{points: [[x,y],…], closed?, type?, level?, offset?, end_offset?, justify?: top|centre|bottom, system?} a pipe for each \
         segment of the points: its section the type's (category pipe: round, `width` the outside diameter), its `justify` line \
         (centre by default) `offset` mm over the level at its start (0: at the level) and `end_offset` at its end (the same: level), \
         for a single segment, so a drain falls and a riser rises; the same point twice and two heights make one stand upright. \
         `system` names the system it belongs to (\"Água fria\", \"Esgoto\")",
        pipe,
    ),
    edit(
        "duct",
        ui_msg!("Duct"),
        "{points: [[x,y],…], closed?, type?, level?, offset?, end_offset?, justify?: top|centre|bottom, system?} a duct for each \
         segment of the points: its section the type's (category duct: `width` across by `depth` deep, or round, `width` the \
         diameter), its `justify` line (centre by default) `offset` mm over the level at its start (0: at the level) and \
         `end_offset` at its end (the same: level), for a single segment; the same point twice and two heights make one stand \
         upright. `system` names the system it belongs to (\"Supply air\", \"Exhaust\")",
        duct,
    ),
    edit(
        "conduit",
        ui_msg!("Conduit"),
        "{points: [[x,y],…], closed?, type?, level?, offset?, end_offset?, justify?: top|centre|bottom, system?} a conduit (eletroduto) \
         for each segment of the points, as `pipe` lays them: round, `width` its outside diameter; `system` names its circuit",
        conduit,
    ),
    edit(
        "cable_tray",
        ui_msg!("Cable Tray"),
        "{points: [[x,y],…], closed?, type?, level?, offset?, end_offset?, justify?: top|centre|bottom, system?} a cable tray (eletrocalha) \
         for each segment of the points, as `pipe` lays them: its section the type's `width` across by `depth` deep",
        cable_tray,
    ),
    edit(
        "wire",
        ui_msg!("Wire"),
        "{points: [[x,y],…], closed?, type?, level?, offset?, end_offset?, justify?: top|centre|bottom, system?} a wire (condutor) for \
         each segment of the points, as `pipe` lays them: round, `width` its outside diameter; `system` names its circuit",
        wire,
    ),
    edit(
        "down_conductor",
        ui_msg!("Down Conductor"),
        "{points: [[x,y],…], closed?, type?, level?, offset?, end_offset?, justify?: top|centre|bottom, system?} a down conductor \
         (condutor de descida, NBR 5419) for each segment of the points, as `pipe` lays them: round, or a flat strip; the same point \
         twice and two heights make one stand upright down a wall; `system` names the protection system it belongs to",
        down_conductor,
    ),
    edit(
        "ground_conductor",
        ui_msg!("Earthing Conductor"),
        "{points: [[x,y],…], closed?, type?, level?, offset?, end_offset?, justify?: top|centre|bottom, system?} an earthing conductor \
         (condutor de aterramento, the ring or mesh of NBR 5419) for each segment of the points, as `pipe` lays them, usually under \
         the level (a negative `offset`)",
        ground_conductor,
    ),
    edit(
        "cabling",
        ui_msg!("Cabling"),
        "{points: [[x,y],…], closed?, type?, level?, offset?, end_offset?, justify?: top|centre|bottom, system?} structured cabling \
         (cabeamento estruturado, NBR 14565) for each segment of the points, as `pipe` lays them: round, `width` the cable's outside \
         diameter; `system` names the link or the network it belongs to",
        cabling,
    ),
    edit(
        "stair",
        ui_msg!("Stair"),
        "{start: [x,y], end?: [x,y] | angle?, level?, top_level?, height?, width?, riser?, tread?, landings?: [{at, turn?, winders?, balance?, length?, width?}, …], \
         line?, offset?, path?, spiral?, sketch?, type?, multistorey?, base_offset?, top_offset?, lock_going?, railings?} a stair from the middle of its first riser at `start`, climbing toward `end` (or `angle` degrees) up to the next level: \
         as many risers as keep each at most `riser` mm, treads `tread` deep (the project's building code's, 180 and 280 with \
         none: `building_code`), `width` wide (1000). One straight \
         run, as long as that makes it (`landings`: \"auto\" gives it the landings its code says are due, straight on); or with landings (each as deep as the stair is wide) after `at` risers, the next run \
         going on as `turn` says: 0 straight on, 90 or -90 turned left or right (or any angle from 5 to 135, the runs sharing the \
         turn's inside corner), 180 or -180 back beside it, to its left or right. \
         A turn with `winders` (1 to 30) has no landing: that many treads fanned round its inside corner, each a riser above the \
         last; a code that does not allow them still builds them, and `stair_check` says so. With `balance` (treads), the winders run that \
         many treads into the flight on each side, and those treads and the winders are redrawn as steps equal along the walk line \
         and along the inside string, so none comes to a point. \
         A landing is `length` deep along the run that climbs onto it (0 or none: as deep as the stair is wide), and the run \
         after it is `width` wide (0 or none: as wide as the run before), after a landing straight on, square or back. \
         `line` says which line of the stair `start` is on, \"left\", \"centre\" (as it is with none) or \"right\" looking up it, \
         and `offset` moves the stair that far to the left of the line: the line stays when the width changes. \
         With `spiral`: {radius, sweep?}, the stair winds about a centre `radius` from its middle line, to the left of its first \
         riser looking up (to the right when negative): every tread a winder, as deep on the middle line as `tread`, or turning \
         `sweep` degrees in all; a spiral has no landings. \
         `type` names its stair type (`type` with category stair: `waist` for a slab under its steps, a monolithic stair; \
         else `tread_thickness`, `riser_thickness`, `nosing`, and `stringer_width` by `stringer_depth` for stringers down its \
         sides; `profile` \"square\" or \"slanted\", a monolithic stair's riser leaning back from the tread's front edge by \
         `nosing`; `free_waist` on straight monolithic flights with square risers and a final tread carries the sloping \
         underside to the vertical ends. `waist_start` sets the foot back from the first nosing (0 follows the riser). `tread_gap` and `riser_gap` \
         leave space behind the finishes. `start_tread` and `end_tread` true to begin with a tread level with the floor before the first riser, and \
         to end with one level with the floor above after the last (else, as it starts, with a riser); `carriage_width` by `carriage_depth` for a stringer down the middle under the treads; `post`, the diameter of a \
         spiral's post at its centre; `material` for its structure; `tread_cover`, `riser_cover`, `cover_nosing` and `cover_side` for finishes laid \
         over it, of `cover_material`, a riser measured finish to finish; `numbers` true to number its treads in plan; `line_visible` and `line_hidden` the line styles its plan draws what shows and what is hidden in, Medium Lines and Hidden Lines when not given; `fill` a fill pattern for what shows; `construction` \"monolithic\", \"stringers\", \"carriage\" or \"treads\", what carries the treads \
         (none: read from the sizes it has); `landing_stringers` true to run a stringed stair's stringers round its landings too; \
         `finish_profile` \"square\", \"rounded\", \"chamfered\" or \"bullnose\", the front edge of the tread finish; `arrow` \
         \"open\", \"filled\", \"hollow\", \"tick\" or \"none\", the head of the walk line in plan; `walk_start` \"none\", \"dot\" or \
         \"circle\", the mark at its foot; `cut_mark` \"zigzag\", \"double\", \"straight\" or \"wave\", the break mark; `walk_rounded` true to round the \
         walk line's corners at a landing); with none it is solid down to its level. \
         With `path`: [{to: [x,y], landing?, arc?, winders?, width?}, …] the stair is drawn along a line from `start`, segment after \
         segment: each on `to` a point, a flight of steps or with `landing` a landing as long as the segment, straight or with \
         `arc` an arc turning through that many degrees (left, or with a minus right), and with `width` as wide as that, not \
         as the stair. A flight has a tread every `tread` of its \
         length; the last flight has the risers left over, however long it is drawn, and what is drawn past the top is left \
         out. Where two flights meet at a corner, the corner is a landing, or with `winders` on the second, winders. A stair \
         with a `path` has no `landings`: its location line (`line`, `offset`) is the path. \
         `edges`: [{landing, normal, by}, …] moves edges of its landings that no step stands on (the free end of a          landing, its outer side): of the `landing`th landing from the foot (0 first), the edge facing `normal` degrees round          from the way the stair starts, `by` mm outward (negative, inward).          With `sketch`: [{riser: [[x,y],[x,y]], outline?: [[x,y],…]}, …] the stair is drawn by hand and needs no `start`: each \
         riser a line from its left end to its right, from the first up, as many risers as are drawn; the tread after a riser \
         is the ground between it and the next, or its `outline` (a landing round a corner). `stair_check` measures what is drawn. \
         `base_offset` stands its foot that far below its level, `top_offset` its top that far below its `top_level` (a stair \
         stopping short of it, as one drawn and finished before its top; negative, above). \
         `lock_going` (true as it starts): drawn along a `path`, every tread `tread` deep; false, each flight's treads stretch or \
         shrink inside the rules so it ends where it was drawn. \
         `multistorey`: with a `top_level` several levels up, it is the stair of its first storey and stands again on each \
         level on the way, each storey with the risers its own height asks and the landings after the same share of them; \
         `stair_check` says how far the storeys' risers differ. \
         With `railings`, a railing down each side too",
        stair,
    )
    .menu("Architecture > Stair"),
    edit(
        "ramp",
        ui_msg!("Ramp"),
        "{start: [x,y], end?: [x,y] | angle?, level?, top_level?, height?, width?, slope?, landings?: [{at, turn?}, …], railings?} a ramp \
         from the middle of its foot at `start`, climbing toward `end` (or `angle` degrees) up to the next level, or `height` mm, \
         `width` wide (1200), at `slope` percent (8.33, 1 in 12), as long as that makes it; with landings `at` mm up, turning \
         as a stair's do, and with `railings`, a railing down each side. Solid down to its level. Or {start, path: [{to: [x,y], \
         landing?, arc?, slope?}, …]}: drawn along a line from `start`, each segment a flight (at its own `slope`, else the \
         ramp's) or a `landing`, straight or an `arc` turning so many degrees (left; right with a minus), climbing as high as \
         its flights rise. Or {sketch: [lines], runs: [[[x,y],[x,y]], …]}: sketched, its two sides as sketch lines and its run \
         lines in `runs` (or sketch lines with `style` \"ramp run\"): the first its start, the second its end, and each two more \
         a landing between them; its flights share its height. `flipped` makes any ramp climb the other way",
        ramp,
    )
    .menu("Architecture > Ramp"),
    edit(
        "railing",
        ui_msg!("Railing"),
        "{host: a stair or a ramp, side?: left|right, type?} | {path: [[x,y],…], level?, base_offset?, node_offsets?: [mm,…], hosts?: [id,…], type?} a \
         railing along the stair's or the ramp's sides (both, or the one going up it on `side`), 50 mm in from its edges and \
         climbing with it, going where it goes; or along `path`, `base_offset` mm above the level, or above the stairs, ramps \
         and floors in `hosts` where it passes over them (see `railing_hosts`). An unhosted path accepts one node offset above its base per point. Its type stacks its rails, posts, balusters and \
         panel over what it runs along",
        railing,
    )
    .menu("Architecture > Railing"),
    edit(
        "railing_hosts",
        ui_msg!("Railing Hosts"),
        "{id, add?: [id,…], remove?: [id,…]} the stairs, ramps, floors, roofs and toposolids railing `id` follows: where its line passes over \
         one it stands on that one's top (the stair or ramp it is made along first, then the rest in the order added), and \
         where over none it keeps the height it had last. Removing the stair or ramp it is made along keeps its line where it \
         is, as a path. Returns {hosts: [id,…]}",
        railing_hosts,
    ),
    edit(
        "railing_part",
        ui_msg!("Railing Part"),
        "{id, part?: {kind: rail|post|baluster|panel, name?, index}, parts?: [part, …], exclude?, height?: mm|null, extend_start?, \
         extend_end?, material?: name|null, params?: {name: value|null}, reset?} changes one part of railing `id` (or each of \
         `parts`) apart from its type: `exclude` leaves it out (true) or puts it back; `height` is a post's or a baluster's \
         from its bottom (null: its type's); `extend_start` and `extend_end` run a rail on, level, past its ends, on top of \
         what its type says; `material` is its own (null: its type's); `params` its values of the project's instance \
         parameters for its category (railingrail, railingpost, railingbaluster, railingpanel); `reset` takes every change \
         off it first. A part is the `index`th of its type's part `name` along the railing (a rail's pieces, a post's or a \
         baluster's places, a panel's bays). Returns {parts: [{kind, name, index, category, ifc, material, excluded, …}]}, \
         every part the railing has; with no change, only that",
        railing_part,
    ),
    edit(
        "roof",
        ui_msg!("Roof"),
        "{level?, boundary?: [[x,y],…], courtyards?: [[[x,y],…],…] | sketch?: [[[x,y],[x,y]],…], slope?, slopes?: [degrees, …], overhang?, pivot_offsets?: [inset from each eave, …], gables?: [edge, …], gable?, offset?, \
         extrusion?, openings?: [[[x,y],…],…], join?, type?} a roof on `level` (by default the one above the lowest), its \
         base `offset` mm above it. Over the walls of the level below, `overhang` mm (500) past their faces; over an explicit \
         `boundary` or `sketch`, eaves `overhang` mm (0) beyond the drawn wall line, the base at it. Round any `courtyards` \
         (holes in it, inside it and apart, with eaves of their own; over the walls, by \
         default each loop of them standing free inside, joined to none of the outer ones and with no room in it): flat \
         at `slope` 0, else every edge sloping up at `slope` degrees (30), hips, valleys and ridges where the slopes meet, \
         but the edges in `gables` (edge i runs from point i to the next, the courtyards' edges numbered on after the \
         boundary's) left upright, gable ends; `gable` leaves a rectangle's short ends upright. `slopes`: a slope in \
         degrees (up to 75) for each edge, numbered as `gables` are, 0 for an edge that takes `slope`; none, every edge \
         does; the eaves stay level and an edge in `gables` stays upright whatever its slope. A `sketch` line may carry \
         a `slope` for the edges along it and `defines_slope` (false makes them upright, true slopes them), overriding \
         the gable choice there. At least one edge of a pitched roof must slope. Or with `extrusion` {line: \
         [[x,y],[x,y]], profile: [[along, up],…], from?, to}: its underside's profile in the upright plane through `line`, \
         along it from its start and up from the base, swept square to it from `from` (0) to `to` mm to its left. \
         `openings` are holes through it in plan; with `join`, a roof it runs into, it ends where it meets that one's top",
        roof,
    )
    .menu("Architecture > Roof"),
    edit(
        "dormer",
        ui_msg!("Dormer"),
        "{host, at: [x, y], width?, height?, slope?, window?, type?} a dormer on roof `host`, its front wall across the \
         slope through `at`: walls of `type` `width` mm (1600) apart, standing on the roof and `height` mm (1200) tall at \
         the front, under a gable roof of its own sloping `slope` degrees (30) that runs back into the host; the host open \
         under it, and with `window` (a window type) a window in its front. Replies with its roof, walls and window",
        dormer,
    )
    .menu("Architecture > Dormer"),
    edit(
        "dimension",
        ui_msg!("Aligned Dimension"),
        "{refs: [ref, …], at: [x, y], level?, view?, ceiling?, kind?: aligned|linear|angular|radial|diameter|arc_length, orient?: \
         horizontal|vertical} `level` is the plan it is in: a level's, a plan view or a detail of a plan; `ceiling: true`, that \
         plan's reflected ceiling plan rather than its floor plan. With a section/elevation `view`, `at` is [along, height] \
         and aligned/linear dimensions take explicit references: levels, grids perpendicular to the view line, detail lines \
         of that view, and what the view sees edge on of walls, floors, ceilings, columns, doors and windows: `face: top` or \
         `bottom` (a floor's or a ceiling's faces, a wall's top and base, a door's or window's head and sill, a column's top \
         and base; not of a sloped or shaped floor, a wall or a column attached to what is over or under it, or a profiled \
         wall), and their upright faces, ends, jambs and centre lines that stand square to the view line; constraints and \
         driving values are not yet supported. \
         aligned (the default): the distances between parallel references, along a line through `at` \
         (between points, along the first two; points and lines, square to the lines); linear: the same with its line \
         horizontal or vertical as `orient` says, or without one as `at` lies: east or west of the points, vertical, else \
         horizontal (its lines must run square to it); angular: the angle between two references that meet, on the side \
         of `at`; radial: a round column's, curved wall's, circle's or arc's radius, toward `at`; diameter: the same \
         across, through its centre; arc_length: how long a curved wall's centre line or face, or an arc, is along it \
         (all of it, or with two point refs after it, between them), its line an arc through `at`. With `id`, it edits that \
         dimension instead: `refs` replaces them (two at least, no duplicates; its locks and segment texts follow the pairs \
         of references they were on, and those of a pair gone are dropped), `at`, `kind`, `orient`, `type`, its text and \
         `equality` change when given; a dimension Align locked can't be edited until its lock is taken off. A ref is {id, face?}: a wall's centre (the default), left or right face (of its \
         start-to-end direction), start or end; a door's or window's centre, or its jamb toward its wall's start or end; \
         a column's or structural column's centre line along its angle (the default; west to east at angle 0), `across`, \
         its centre line square to that (south to north), its left or right face (of its angle's direction: north or \
         south), or its start or end cap (west or east); a round column has only its two centre lines (radial: its edge); \
         a grid's line; a straight detail line, or its start or end (radial: a circle or an arc of one); a component's \
         reference planes that stand upright and are a reference, where it stands: its centre line along it (the default, \
         its object's Center (Front/Back)), `across` (Center (Left/Right)), or any other plane of its object by its GUID, \
         `face: {plane: GUID}`. A linked model's element too: `{id, face?, link}`, `id` its GUID in the linked file and \
         `link` the link, or the id the views give it (from 100000000 up), which the dimension keeps as those; it is measured \
         where the link stands and follows it, is never locked or kept equal, and stays, undrawn, while the link isn't \
         loaded. With `point: \
         start|end`, {id, face?, point} is the point at that end of the line: a wall's centre line's end, a face's \
         corner, a column's corner or centre line's end, a grid's, a detail line's (of any shape) or a jamb's end. Or a \
         point [x, y] on one of those lines (for radial and diameter, on a round edge; for arc_length, on the arc), or \
         {endpoint: [x, y]}, the end of one nearest it, within 100 mm, found in the plan of `level` as it draws it: among \
         the walls and columns its cut plane passes through, whatever level they stand on (a column from a level below \
         that runs up through it too), their doors and windows, the grids, the components on its level (their \
         reference planes) and the plan's detail lines. It follows what it \
         measures",
        dimension,
    ),
    edit(
        "dimension_3d",
        ui_msg!("Aligned Dimension in 3D"),
        "{refs: [ref, ref], at: [x, y, z], view?, type?} an aligned dimension in a 3D view (the default 3D view unless `view` \
         names another, by name or id), kept by the view and drawn in it and on a sheet that holds it: how far apart its two \
         references are, along a line through `at` moved square off them. A ref is {at: [x, y, z]}, a point of the model, or \
         {at, edge: [[x, y, z], [x, y, z]]}, a point on an edge, which it measures square to (from a point, to the edge's line; \
         between two parallel edges, how far apart they are). `type` is a dimension type, the aligned one's unless told. On the \
         desktop, Aligned Dimension in the 3D view runs it. Returns its id and its length",
        dimension_3d,
    ),
    edit(
        "text",
        ui_msg!("Text"),
        "{text, at: [x, y], view?, ceiling?, type?, lettering?: {font?, size?, bold?, italic?, underline?, strike?, width_factor?, tracking?, line_spacing?, \
         color?, border?, border_offset?, border_pen?, border_size?, background?, pen?}, angle?, align?: left | center | right | justify, alignment_width?: paper mm, \
         wrap?, anchor?, readable?, leader?: [x, y], leader_kind?, override_format?, runs?: [{from, to, bold?, italic?, underline?, strike?, \
         script?: super | sub, font?, size?, pen?, align?, paragraph?: {line_spacing?, first?, left?, right?, tabs?}}, …]} a text note. \
         `lettering` is the note's own font and settings, over its type's, which others don't share (`modify` with `lettering` changes what it says and \
         keeps the rest; a new `type`, or null, drops it). `background` hides the drawing under it: 0, the paper, else a pen of the view's set; `pen` is the set's pen the note is in, in place of `color`. \
         `alignment_width` is its block's width, and with `wrap` its lines break at spaces to fit it. `anchor` is the point of the block that stays at `at` \
         as it is written (`modify` with another alone leaves the block where it is): top_left (the default), top, top_right, left, center, right, bottom_left, bottom or bottom_right. `readable` \
         turns it half round when it would read upside down. \
         A run's `align` and `paragraph` set each paragraph it touches: the first line's indent, the other lines' (`left`), the right one's, the tab \
         stops from the block's left, in paper mm, and its line spacing. \
         The first line's top left is at `at` unless `anchor` says otherwise, in a view by name or id: a level's \
         plan (the lowest by default; `at` in plan mm; `ceiling: true`, its reflected ceiling plan), a section or an elevation (`at` along its line from its start, and \
         up), or a sheet by number (`at` in paper mm). Lettered as its text `type` says (2.5mm unless told; `text_type` \
         lists and makes them: its font, its size, its border), turned `angle` degrees counter-clockwise; with `leader`, a \
         line to that point, `leader_kind` being how it runs there: `straight` (the default), `two_segment` (a shoulder \
         level with the note, its lettering's height long, then to the point) or `curved` (an arc bowing from that \
         shoulder's corner). Lines break at \\n. With `override_format`, each run makes characters `from` up to `to` \
         (counted in characters, a line break one) in a font and height (mm), bold, italic, underlined, struck out, raised or lowered or in a pen, whatever the type \
         says; they stay when the type changes, and `modify` with a new `text` alone keeps them on what didn't change. Unspecified \
         attributes follow the note's lettering",
        text_note,
    ),
    edit(
        "annotation",
        ui_msg!("Annotation Symbol"),
        "{object, variant?, sheet? | view?, at: [x, y], angle?, mirrored?, values?: {parameter: value}} an annotation \
         variant placed in a sheet or a flat view: a level's plan, a plan view, a ceiling plan, a section, an \
         elevation or a detail view. `object` must be of category `annotation`. The first variant is the default. `at` is \
         in the view's own terms: paper mm on a sheet, plan mm in a plan, along the section's line and up in a section or \
         an elevation. Its `scale_with_view` option decides whether its millimetres are the paper's and grow with the view \
         (1 × 1 at 1:100 is 100 × 100 in the model) or the model's and stay as they are; its `text_upright` option keeps \
         its labels horizontal when the instance turns, and `text_rotates` turns them with it but flips a half-turn back. \
         `values` sets its instance parameters. Returns {id, object, variant, view, sheet, at, size, scale_with_view, \
         text_upright, text_rotates}",
        annotation,
    ),
    edit(
        "table",
        ui_msg!("TextTable"),
        "{id?, sheet?, view?, at: [x, y], columns?: [{heading, width?, align?}], rows?: [[text | {value, source}]], \
         merges?: [{row, col, span}], style?, title?, width?} a table on a sheet (paper mm) or in a view: columns with \
         widths (0: as wide as its cells) and alignment, rows of literal text or sources — {parameter: name}, \
         {schedule: name, field, total?} or {formula: \"{Column} * 1.05\"} — cells merged to the right, and a title. With \
         `id` it edits the table named; `refresh_table` reads its sources again. Returns its id and size",
        table_note,
    ),
    edit(
        "legend",
        ui_msg!("Legend"),
        "{id?, sheet?, view?, at: [x, y], category, types?: [name], columns?: [heading | {heading, width?, align?}], \
         title?, width?, style?} a legend of a category's types: a sample beside each name, then the columns asked for \
         (Type, Thickness, Width, Height, Size, Material). None of `types`, every type of the category",
        legend_note,
    ),
    edit(
        "note_block",
        ui_msg!("Note Block"),
        "{id?, sheet?, view?, at: [x, y], width?, items: [text], title?, style?} a numbered note block: one column, each \
         item numbered and wrapped at `width` mm; edited as a table with `table` and `refresh_table`",
        note_block,
    ),
    edit(
        "refresh_table",
        ui_msg!("Refresh Table"),
        "{id | ids} read every table, legend and note block named again from the model: a legend's types, a note block's \
         items, and every cell's parameter, schedule total or formula. Returns the tables as they now read",
        refresh_table,
    ),
    edit(
        "text_type",
        ui_msg!("Text Types"),
        "{name?, font?, size?, bold?, italic?, underline?, strike?, width_factor?, tracking?, line_spacing?, color?, border?, border_offset?, border_pen?, border_size?: [width_mm,height_mm] or null, \
         background?: 0 (the paper), a pen or null, like?, rename?, delete?: true} a text type of the project's: its `font`, any the system has, or one OpenArchiStudio carries \
         (IBM Plex Sans, IBM Plex Mono, OpenArchiStudio Lettering: single-stroke capitals); Arial, the default, letters on any system \
         (where it isn't installed, Liberation Sans, Arimo, Helvetica or the like stands in, else IBM Plex Sans), and a font a \
         file names that this system hasn't is stood in for likewise. Its capitals' height on paper (`size`, mm, 2.5 for a new \
         one), bold, italic and underlined or not (an object's own bold and italic faces where it has them), `width_factor` (1: \
         as the font draws it), `tracking` (letter spacing factor, 0.1 to 10, normally 1), its colour (\"#rrggbb\" or [r, g, b], black unless told), and whether a border is drawn round \
         its notes, `border_offset` mm on paper out from their text (where a leader starts too; 1), in pen `border_pen` (0 to \
         16; 1). A new one starts as `like` says, or as 2.5mm Arial. A project starts with 2.5mm, 3.5mm and 5mm. `rename` \
         renames it, its notes following; `delete` takes it away while no note is of it. Without `name`, it lists every type, \
         the fonts this system has, and the font that letters each type here (`drawn_with`). Under a built-in technical standard its \
         text types are read-only: `custom_standard` makes a copy",
        text_type,
    ),
    edit(
        "dimension_constraint",
        ui_msg!("Dimension Constraints"),
        "{id, equal?: bool, locked?: [segment, …]} an aligned or linear dimension's constraints: \
         `equal` keeps its segments equal (what it measures to between its first and last moves to keep them so, its ends \
         staying); `locked` lists the segments (counted from 0, west to east or south to north) kept at the lengths they \
         have now. After any command, what a constrained dimension measures to moves with what the command moved, or the \
         command is refused, saying which dimension can't be kept",
        dimension_constraint,
    ),
    edit(
        "dimension_segment",
        ui_msg!("Delete Dimension Segment"),
        "{id, segment} takes one segment out of an aligned or a linear dimension's chain: the chains either side of it stay, \
         each measured to the references it had, so the deleted segment's measures are not made one with a neighbour; the left \
         chain keeps this dimension, the right one is new at the same line. A chain left with one segment loses its equality, \
         and a chain's only segment takes the dimension away. Locks and segment texts follow the references that remain. \
         Returns {id, deleted, values, right?, right_values?}, or {deleted: id}",
        dimension_segment,
    ),
    edit(
        "dimension_text",
        ui_msg!("Dimension Text"),
        "{id, segment?, prefix?, suffix?, above?, below?, replace?, offset?, lettering?, full_span?} a dimension's text: what goes \
         before and after its numbers, over and under them, or in place of them. With `segment` (its numbers counted from 0, \
         west to east or south to north, as `labels` lists them), that one's own, over the dimension's where it says \
         something. An empty text clears it. Move a linear number independently with offset [along, above] in model mm \
         from the midpoint of the segment, or null for automatic placement. Projected chain spans accept offset, lettering and replace. \
         For a recovered chain with a saved subspan, full_span true measures between the surviving witnesses. Set false to use \
         the saved subspan while the distance between those witnesses is unchanged. \
         Set lettering for one linear number (font, text_size, text_number, bold, italic, underline, tracking, width_factor, \
         horizontal_text, background, background_number, framed, frame_number). Null restores the type. \
         A replacement can include {value} for the current measurement.",
        dimension_text,
    ),
    edit(
        "dimension_type",
        ui_msg!("Dimension Types"),
        "{name?, like?, rename?, delete?: true, …values} a project dimension type, \
         lengths mm on paper. Graphics: `string` continuous|baseline|ordinate (Dimension String Type; baseline lines \
         `baseline_spacing` apart, 7), `tick` diagonal|half_diagonal|right_angle|crossbar|chevron|ring|crossed_ring|target|dot|none or \
         arrow|open_arrow|hollow_arrow (also with wide_ or notched_ prefix), `tick_size` (2), `line_pen` and `tick_pen` \
         (0 to 16; 4 and 7), `color` (\"#rrggbb\" or [r, g, b]), `line_extension` past the outer witness lines (0.8), `witness` \
         hidden|short|gap_to_element|fixed (short extends by `witness_extension` on both sides), \
         `line_number`, `marker_number`, `text_number` (1 to 255 in the active pen set, 0 to inherit), \
         `witness_length` when fixed (5), `witness_gap` off what it measures \
         (0.6), `witness_extension` past the dimension line (0.8), `centre_mark` on radial and diameter ones. Text: `font` (as \
         text types take; Arial), `text_size` (2.5), `bold`, `italic`, `underline`, `width_factor` (1), `text_offset` off \
         the line (1), `text_position` above|inline|below, `text_only` hides the dimension line, witnesses and markers, \
         `text_fit` classic|flexible|centred|none on short intervals, `allow_below`, `shift_neighbours`, `overlap_markers`, \
         `background` opaque|transparent, `background_number` (0 for paper), `framed`, `frame_number`, `horizontal_text`, \
         `tracking` (1), `read` up_then_left|up_then_right (Read Convention), `units` (mm, cm, \
         m, in, ft, ft-in; null for the project's) and `decimals` (0 to 6; null as the units show), `radius_symbol` (R), \
         `diameter_symbol` (Ø), `equality_text` (EQ). A new one starts as `like` says, else as the default. A project starts \
         with `Diagonal - 2.5mm Arial` (aligned, linear, angular and arc length dimensions start in it) and `Arrow - 2.5mm \
         Arial` (radial and diameter ones). `rename` renames it, its dimensions following; `delete` takes it away while no \
         dimension is of it. Without `name`, it lists every type",
        dimension_type,
    ),
    edit(
        "grid_type",
        ui_msg!("Grid Types"),
        "{name?, like?, rename?, delete?: true, …values} a project grid type: `symbol` \
         bubble|annotation_object|none, `start_marker` and `end_marker` (both true by default), `bubble_diameter` (0.5 to 100 mm on paper, \
         null to fit the name), `automatic_sections` (show it in sections without explicit extents, true by default), \
         and `heading` {object?: {name, variant?, offset?, values?, bindings?}}. Graphics: `line_pattern` (a \
         line pattern of the project's, mm on paper; null, a solid line), `line_pen` (0 to 16; 4), `color` \
         (\"#rrggbb\" or [r, g, b]; #3c6496). Text: `font` (as text types take; Arial), `text_size` (2.5 mm), `bold`, \
         `italic`, `underline`, `width_factor` (1). A new one starts as `like` says, else as the default. A project starts with \
         `Grid - ISO 128` (a new grid's type), `Grid - DIN 1356`, `Grid - ASME Y14.2`, `Grid - Architectural`, `Grid - \
         Continuous` and `Grid - Compact`, each on its own line pattern. `rename` renames it, its grids following; `delete` \
         takes it away while no grid is of it. Without `name`, it lists every type and the project's line patterns",
        grid_type,
    ),
    edit(
        "spot",
        ui_msg!("Spot Elevation"),
        "{at: [x, y], view?, host?, origin?: base|survey, type?} a spot elevation: in a level's plan (the lowest by default), the \
         height of the top of what stands on the level at `at` (or of `host`), following it; in a section or an elevation, \
         of its point `at`, along and up. It reads from `origin`: the Project Base Point (the default) or the Survey Point, \
         the shared elevation, and is lettered in its type `type` (`spot_elevation_type`; the default without one); the reply \
         gives `text`, its label. In a plan, `ceiling: true` puts it in the plan's reflected ceiling plan instead of its floor \
         plan",
        spot,
    ),
    edit(
        "spot_coordinate",
        ui_msg!("Spot Coordinate"),
        "{at: [x, y], view?, ceiling?, type?, origin?: base|survey|internal, host?, end?: [x, y], leader?, shoulder?} a spot \
         coordinate in a level's plan (the lowest by default): the north and east of `at`, and its elevation, as its type \
         (`spot_coordinate_type`) says. Without `type`, the project's type that reads from `origin`: the Survey Point (the \
         shared coordinates of the active location, in metres) by default; `base`, the Project Base Point; `internal`. Its elevation is of the top of `host` (else of \
         what stands at `at`, else of the level). Its leader runs from `at` to `end` (else up and to the right, 8 mm on \
         paper), its text on a shoulder there; `leader: false` puts the text beside the point, `shoulder: false` leaves the \
         shoulder out. `modify` changes `type`, `end`, `leader` and `shoulder`. `ceiling: true` puts it in the plan's reflected \
         ceiling plan. The reply gives `north`, `east` (mm) and `text`, its lines",
        spot_coordinate,
    ),
    edit(
        "north_arrow",
        ui_msg!("North Arrow"),
        "{at: [x, y], view?} place an arrow pointing to true north in a plan (the lowest by default). Its direction \
         follows the active project location and its size stays fixed on paper",
        north_arrow,
    ),
    edit(
        "spot_coordinate_type",
        ui_msg!("Spot Coordinate Types"),
        "{name?, like?, rename?, delete?: true, …values} a project spot coordinate type, \
         lengths mm on paper. Constraints: `rotate_with_component` (its text turns with the component it reads). \
         Graphics: `leader_arrowhead` filled|empty|dot|empty_dot|none, `arrowhead_size` (2.5), `leader_pen` and \
         `arrowhead_pen` (0 to 16; 1), `leader_color` (\"#rrggbb\" or [r, g, b]), `symbol` none|cross|target, \
         `symbol_size` (3). Text: `font` (Arial), `text_size` (2.5), `bold`, `italic`, `underline`, `width_factor` (1), \
         `text_color`, `text_offset_leader` (1), `text_offset_symbol` (1), `text_location` above_leader|below_leader, \
         `background` opaque|transparent, `origin` base|survey|internal (Coordinate Origin), `top` and `bottom` \
         north_south|east_west|none (Top Value, Bottom Value), `north_south_indicator` (\"N \"), `east_west_indicator` \
         (\"E \"), `include_elevation`, `elevation_indicator` (\"EL \"), `indicator` prefix|suffix, `units` (mm, cm, m, in, \
         ft, ft-in; null for the project's) and `decimals` (0 to 6), `alternate` none|right|below with \
         `alternate_units`, `alternate_decimals`, `alternate_prefix` and `alternate_suffix`. A new one starts as `like` \
         says, else as the default. A project starts with `Spot Coordinate - Project Base Point` and `Spot Coordinate - \
         Survey Point`. `rename` renames it, its spot coordinates following; `delete` takes it away while none is of it. \
         Without `name`, it lists every type",
        spot_coordinate_type,
    ),
    edit(
        "spot_elevation_type",
        ui_msg!("Spot Elevation Types"),
        "{name?, like?, rename?, delete?: true, …values} a spot elevation type of the project's: `units` (mm, cm, m, in, ft, \
         ft-in; null for the project's), `decimals` (0 to 6; null for the project's precision; not in inches or feet and \
         inches), `symbol` none|triangle|rectangle|annotation_object (rectangle puts the label in a rectangular frame, as \
         Ukrainian drawings mark a level; annotation_object uses `heading.object`), `symbol_size` (5), `heading` \
         {object?: {name, variant?, offset?, values?, bindings?}, text_offset?, \
         label?}, and its text's `font` (OpenArchiStudio Lettering), `text_size` (2.0), `bold`, `italic`, `underline`, \
         `width_factor` (1) and `text_color`. A new one starts as `like` says, else as the default. A \
         project starts with `Spot Elevation`. `rename` renames it, its spot elevations following; `delete` takes it away \
         while none is of it. Without `name`, it lists every type and the system's fonts. Under a built-in technical standard \
         its spot elevation types are read-only: `custom_standard` makes a copy",
        spot_elevation_type,
    ),
    edit(
        "level_type",
        ui_msg!("Level Types"),
        "{name?, like?, rename?, delete?: true, …values} a level type of the project's: `units` (mm, cm, m, in, ft, ft-in; \
         null for the project's), `decimals` (0 to 6; null for the project's precision; not in inches or feet and inches), \
         `show_name` (true), `symbol` none|triangle|circle|annotation_object, `symbol_size` (5), `heading` {object?, type?, offset?, \
         params?, bindings?, text_offset?, label?}, and its text's `font` (OpenArchiStudio Lettering), `text_size` (2.0), \
         `bold`, `italic`, `underline`, `width_factor` (1) and `text_color`. A new one starts as `like` says, else as \
         the default. A project starts with `Level Head`. `rename` renames it, its levels following; `delete` takes it away \
         while no level is of it. Without `name`, it lists every type and the system's fonts. Under a built-in technical \
         standard its level types are read-only: `custom_standard` makes a copy",
        level_type,
    ),
    edit(
        "section_type",
        ui_msg!("Section Types"),
        "{name?, like?, rename?, delete?: true, …values} a section type of the project's: `start_marker` \
         flag|tick|annotation_object|none, `end_marker` flag|tick|annotation_object|none, `start_object` and \
         `end_object` {name, variant?, offset?, values?, bindings?} when that end is annotation_object, `heading` \
         {object?: {name, variant?, offset?, values?, bindings?}, text_offset?, label?}, `numbering` {mode manual|auto, style \
         arabic|cyrillic_upper, next?, prefix?, suffix?, separator?, exclude?}, and \
         its text's `font` (OpenArchiStudio Lettering), `text_size`, `bold`, `italic`, `underline`, `width_factor` and \
         `text_color`. A new one starts as `like` says, else as the default. A project starts with `Section Head`. \
         `rename` renames it, its sections following; `delete` takes it away while none is of it. Without `name`, it \
         lists every type and the system's fonts. Under a built-in technical standard its section types are read-only: \
         `custom_standard` makes a copy",
        section_type,
    ),
    edit(
        "elevation_type",
        ui_msg!("Elevation Types"),
        "{name?, like?, rename?, delete?: true, …values} an elevation type of the project's: `marker` \
         circle_flag|arrow|annotation_object|none, `heading` {object?: {name, variant?, offset?, values?, bindings?}, text_offset?, \
         label?}, `numbering` {mode manual|auto, \
         style arabic|cyrillic_upper, next?, prefix?, suffix?, separator?, exclude?}, and its text's `font` (OpenArchiStudio \
         Lettering), `text_size`, `bold`, `italic`, `underline`, `width_factor` and `text_color`. A new one starts as \
         `like` says, else as the default. A project starts with `Elevation Head`. `rename` renames it, its elevations \
         following; `delete` takes it away while none is of it. Without `name`, it lists every type and the system's fonts. Under a built-in technical standard its elevation types are read-only: \
         `custom_standard` makes a copy",
        elevation_type,
    ),
    edit(
        "spot_slope",
        ui_msg!("Spot Slope"),
        "{at: [x, y], view?, ceiling?, host?} a spot slope in a level's plan (the lowest by default; `ceiling: true`, its \
         reflected ceiling plan): how steeply the top of the floor \
         or roof at `at` (or `host`) falls there, %, an arrow pointing downhill; it follows the top. The reply gives `slope` \
         and `toward`, the way down in plan (null on the level)",
        spot_slope,
    ),
    edit(
        "tag",
        ui_msg!("Tag by Category"),
        "{ids?: [id,…], label?, level?, ceiling?, category?, offset?: [dx, dy], leader?} tags elements with a field of theirs: a door's or \
         window's mark, a room's name, else the type, or `label`, any field its category's schedule has (`Height`, `Area`, a \
         project parameter); doors, windows, walls, columns, components, floors, ceilings, roofs, rooms, runs and stairs. `offset` \
         mm from the point it names (beside the wall for a door or window, else up and right); without ids, every door and window \
         on the level not tagged yet, or of `category`. `level` is the plan it is in: a level's, a plan view or a detail of a \
         plan; `ceiling: true`, that plan's reflected ceiling plan rather than its floor plan",
        tag,
    ),
    edit(
        "section",
        ui_msg!("Section"),
        "{start: [x,y], end: [x,y], near?, depth?, name?, type?, number?} a section view along the line, looking to its left \
         (drawn west to east, it looks north): it cuts the model at the line and sees from `near` mm past it (0, its line, \
         without one) to `depth` mm past it, or everything without a far clip. `type` names a section type; at an automatic \
         type a new section takes the next `number`",
        section,
    ),
    edit(
        "elevation",
        ui_msg!("Elevation"),
        "{on?: id, reference?: [[x,y],[x,y]], facing?: north|south|east|west, at?: [x,y], start?, end?, near?, depth?, name?, \
         type?, number?} an elevation view. It sees from `near` mm past its line (0, its line, without one) to `depth` mm \
         past it, or everything without a far clip. With `on` (a wall, a line, a floor's, roof's or ceiling's edge, a grid or any element with a straight \
         edge, the project's or a link's by the id its view gives it) and `at`, it looks square at that element's straight edge \
         nearest `at` (a wall's centre line) from `at`'s side of it: its mark stands at `at`, or 1.5 m out from the edge when \
         `at` is on it (within a metre). `reference` gives the line itself instead of `on`. That line is kept in the \
         elevation as `reference`, a line of its own and no tie to the element: moved to the line's other side the elevation \
         turns round to look at it still, and `modify` with `reference` null lets it go. Without those, of the building's \
         side `facing` (North shows the north side, looking south), from 3 m out, or through `at`; with `at` alone, of the \
         side it's on; with `start` and `end`, along that line, looking to its left; with none, the four not there yet",
        elevation,
    ),
    edit(
        "sheet",
        ui_msg!("Sheet"),
        "{number?, name?, size?: ISO A0–A4|ISO B1–B4|ARCH A–E|ARCH E1–E3|ANSI A–E|SUPER B|width x height in mm, \
         orientation?: landscape|portrait, title_block?, params?} a sheet, with a title block object placed on it at its \
         paper's origin: `title_block` \"Object: Variant\" (or the object's name), the project's first title block \
         object without one (the Default Title Block, made from the standard, when it has none), or \"none\" (or false) for \
         none at all. Its paper is the title block variant's Sheet Width and Sheet Height: `size` and `orientation` pick the \
         variant for that paper size or create one if missing. A sheet \
         with no title block is on paper of its own `size` and `orientation` (A3 landscape by default): named sizes \
         landscape, custom ones as given, 20 to 10000 mm a side; `portrait` swaps the paper's width and height and keeps \
         the views where they are. `params` are its values of the project parameters for sheets, which its title block's \
         labels of them letter (`modify` changes them later). Numbers run A101, A102…. Returns {id, number, title_block: \
         \"Object: Type\" or null}",
        new_sheet,
    ),
    edit_files(
        "title_block",
        ui_msg!("Title Block"),
        "{sheet?, type?, name?, starter?, path?, units?: auto|mm|cm|m|in|ft, sizes?} title blocks, objects of the \
         `title_block` category (`object` makes and edits one in full). With `sheet` (an id or a number), puts the title block \
         `type` (\"Object: Type\", or an object's name for its type of the standard's paper, else its first) on that sheet at \
         its paper's origin, in place of the one it has, or with `type` \"none\" takes it off; the sheet's paper is the \
         type's. With `name`, makes a title block object of that name from a `starter` (a ready-made one: ISO 7200, ASME \
         Y14.1 and NBR 16752 each for small papers and large ones, its labels in the project's language), from a DXF `path` \
         (or a DWG, which the desktop and the command line read as DXF) drawn at full size on paper, in `units` (auto: the \
         file's own, else mm): its lines, arcs, circles and polylines as lines, its solid hatches as fills and its texts as \
         labels, or the built-in box; what it draws stands in the bottom right corner inside the standard's border, and a \
         `{KEY}` its texts name becomes a label of a parameter of that name, or of the built-in one it is (SHEET_NUMBER is \
         Sheet Number). `sizes` [\"A3\", \"A1\", …] are its types' papers (A3 without). Without either, the project's title \
         block objects and their types' papers, the built-in parameters every title block's labels read (Sheet Number, Sheet \
         Name, Scale, Project Name, Client Name, …), which a sheet and the project's information fill in, and the starters",
        title_block,
        // The DXF or DWG `path` names, when it names one.
        Files::Conditional,
    ),
    edit(
        "place",
        ui_msg!("Place View"),
        "{sheet: number or id, view: a level's, section's, elevation's, schedule's or 3D view's name or id, at?: [x, y], \
         scale?, angle?, azimuth?, elevation?, detail_number?: positive integer, hide_title?, title_layout?: {text?, \
         offset?: [x, y] from top centre in mm, width?, align?: left|center|right, font?, size?, pen?, line_pen?: pen or null, \
         show_scale?} for an upper title (modify with title_layout: null to restore the default)} puts the view on the sheet at 1 : `scale` (by \
         default the view's own, see `scale`; an \
         unscaled 3D view uses the finest offered project scale from the default up that fits the sheet's room, or the coarsest \
         if none fits; a schedule keeps its size), its middle `at` mm from the paper's bottom left corner (by default in a free \
         spot clear of the other views, their titles and the title block, or in the title block's drawing area; right of all \
         views when full); `angle` turns it counter-clockwise about its middle, degrees, 0 by default, and the free spot and \
         the paper test use its turned bounds; a view goes on one sheet. `detail_number` is only for a section and is unique \
         on the sheet; `modify` can renumber it or clear it with null. Returns {id, at, scale, angle}, and a `warning` when \
         the view or its title reaches past the paper. Told a scale of its own, the viewport keeps it whatever the view's later \
         changes, until `modify {follow_scale: true}`, which gives it the view's scale again, whatever `scale` comes with it. A \
         schedule (Room Schedule, Door Schedule…) or the 3D view ({3D}, seen from `azimuth` and `elevation` degrees) comes to be \
         as it's first placed",
        place,
    ),
    edit(
        "detail_view",
        ui_msg!("Callout"),
        "{parent: a plan's, section's or elevation's name or id, region: [[x, y], [x, y]], scale?: 1–50, name?, number?} a \
         callout: a fragment of its parent drawn larger, at 1 : `scale` (5 by default), cropped to `region` (in the \
         parent's coordinates: its south-west and north-east corners in a plan, its distance along the line and its heights in \
         a section or an elevation), with a callout on the parent that opens it. Its annotation (lines, regions, text, \
         dimensions) is in the parent's coordinates, so it follows the model and stays put when `modify` moves the region. \
         `number` is its mark on the callout (`У-03`; made in order when not given), and its name follows it",
        detail_view,
    ),
    edit(
        "crop",
        ui_msg!("Crop View"),
        "{view, region?: [[x, y], [x, y]] | null} crops a level's plan to the region's south-west and north-east corners \
         (plan mm), or a section or an elevation to its bottom left and top right (along its line from its start, and up: \
         its line then runs between them, and the notes in it stay put); null uncrops it; without a region, it crops to \
         what the view shows now",
        crop,
    ),
    edit(
        "duplicate_view",
        ui_msg!("Duplicate View"),
        "{view, mode?: duplicate|detailing|dependent, name?} duplicates a plan (a level's own plan, or a plan view), a section \
         or an elevation. A section or an elevation accepts only `duplicate`: a new independent one with the same cut line or \
         direction, reference, mark, depth, crop, graphics, assigned template, scale and underlay, without annotation. \
         A 3D document gets a separate projection linked to the same model. Use detailing to copy its notes and dimensions. For plans, `duplicate` (the default) has \
         the same view range, crop and graphics and no annotation of its own; `detailing` copies the view's annotations, \
         symbols, tables and view-specific images with their layers; `dependent` follows its parent's view range, graphics, scale and detail \
         (change those in the parent), has a crop of its own and shows its parent's annotation as well as its own. Named \
         `name`, else `<view> Copy 1` (`<view> Dependent 1`). Commands that take a level or a view take it by name or id, \
         and what is drawn, dimensioned, tagged or noted there is in it",
        duplicate_view,
    ),
    edit(
        "underlay",
        ui_msg!("Underlay"),
        "{view, source?: view | null, on?, color?: \"#rrggbb\" | [r, g, b], fills?, hide_annotation?, front?, offset?: [x, y], \
         move?: [dx, dy], angle?, rotate?: degrees, about?: [x, y], reset?} another view drawn under plan, section or elevation \
         `view`, as Archicad's Trace & Reference: any plan (a level's or a plan view), section or elevation but itself, as its own \
         view range, graphics and crop draw it, in one colour (`color`, orange until given another), never picked, only snapped \
         to. `source` picks it (by name or id) and turns it on; null takes the underlay off the view; `on` false hides it and \
         keeps its settings. `fills` (true) draws its fills and patterns in a light wash of its colour; `hide_annotation` (true) \
         leaves out its dimensions, tags, notes, grids, levels and other annotation; `front` draws it over the view instead of \
         under it. It is fitted by the internal origin (in a section, where it falls along the line, at height 0); `offset` \
         (mm, in the view's own axes: a plan's east and north, a section's along and up) and `angle` (degrees \
         counter-clockwise) set where it is, `move` moves it by as much again, `rotate` turns it by that many degrees about \
         `about` (the internal origin's place without one), and `reset` puts it back on the internal origin. The underlay is \
         the view's, saved with it, and a duplicate of the view has it too. It is a \
         working aid: it is not printed, exported or put on sheets. Without any of these it only says what the \
         view has",
        underlay_cmd,
    ),
    edit(
        "scale",
        ui_msg!("View Scale"),
        "{view, scale?: 1 | … | 100000} a plan's, section's or elevation's scale, 1 : `scale`: the paper the view stands for, \
         1 mm of paper being `scale` mm of the model. Its annotation (lettering, grid bubbles, tags, dimension ticks…) and its \
         line weights (pens) are that paper's, so a screen shows them as the paper would at its zoom. Every view has one: \
         1 : 100 until it is given another, and null is refused. A view placed on a sheet takes it for the viewport's scale, and \
         the viewports of it there follow when it changes, unless one was placed at a scale of its own. Without `scale` it \
         only says what the view has",
        view_scale,
    ),
    edit(
        "detail",
        ui_msg!("Detail Level"),
        "{view, detail?: coarse | medium | fine} how much a plan, a section or an elevation draws of what it cuts: coarse, one \
         poché and openings as their gaps; medium, compound layers with the lines between them and an opening's leaf, swing and \
         glass; fine (the default), the layers' patterns and a floor's surface pattern too. An object's forms and symbols with \
         Visibility Settings (`object` `visibility`) are drawn only at the levels they tick, in every view. A 3D view (`{3D}` \
         for the default one, made when its level first changes) has a detail level too, which only those settings read. \
         Without `detail` it only says what the view has",
        view_detail,
    ),
    edit(
        "stair_storeys",
        ui_msg!("Separate Storeys"),
        "{id} makes multistorey stair `id` a stair for each storey it climbs, each on its own level up to the next, so any one \
         of them can be changed apart from the others. The first stays stair `id`; the answer lists the others. The stairs are \
         as they were, storey by storey",
        stair_storeys,
    ),
    edit(
        "stair_display",
        ui_msg!("Stair Display"),
        "{view, below?, same?, above?, by_type?: true} how stairs show in a plan view, in place of what each stair's type says: \
         `below`, `same` and `above` for the level under a stair, its own level and the level it climbs to, each \
         break_visible_hidden, no_break_visible, below_visible, above_visible, no_break_hidden, above_hidden, below_hidden, \
         break_all_visible, break_hidden_visible or not_shown; one not given stays as the view has it (as the usual type has it, the \
         first time). `by_type`: true goes back to each type's own. Without any it only says what the view has",
        stair_display,
    ),
    edit(
        "visual_style",
        ui_msg!("Visual Style"),
        "{view?: \"{3D}\" | a 3D view's name or id, style?: shaded | hidden_line | wireframe} how a 3D view draws its surfaces: \
         shaded (lit, in their materials' colours and textures, the default); hidden_line (paper-white with their edges, what \
         a face hides staying hidden); wireframe (every edge, seen through the faces). Without `style` it only says what the \
         view has; the default 3D view comes to be as it is first changed",
        visual_style,
    ),
    edit(
        "type",
        ui_msg!("Edit Type"),
        "{category: wall|floor|ceiling|door|window|column|structuralcolumn|footing|roof|railing|room|toposolid|framing|opening surround|beam|stripfooting|pipe|duct|conduit|\
         cabletray|wire|downconductor|groundconductor|cable|curtainpanel|mullion|cornermullion, name, thickness?, tangent_arcs? (floors, build arc faces on tangents) | width?, height?, sill?, operation? | width?, depth?, round?, sides? (round columns, 8 to 256), \
         material?, steps?: [{from,width,depth}], profile?, shape?, outline?, web?, flange?, radius?, clear_section? | height?, spacing?, rails?, posts?, panel?, transition?, extra?, extension?, plan?, line_visible?, line_hidden? | floor?, floor_offset?, ceiling?, ceiling_offset?, colour?\
         | spacing?, layout?, thickness?, depth?, material?, bottom_plates?, top_plates?, kings?, jacks?, window_rough?, door_rough?, headers?, \
         sill_plates?, corner?, tee?, blocking?, stock?, rim?, lap?, bridging?, trimmers?, under_partitions?, ridge? | outside?, inside?, omit_jambs?, head?, sill_return?, inner_reveal?, lintel?, outer_sill?, inner_sill?, subframe?, fixed_hole?} creates the type, or \
         changes it everywhere it's used. \
         A straight wall's `wall_section` ({name, skins: [{outline: [[x,z], ...], material?, exterior_edges?}]}, null to remove) sweeps a section in mm \
         from the inside face towards the outside face, scaled to the type thickness and wall height. \
         Optional `exterior_edges` on each skin lists the one-based outline edges for its net face area. \
         Omit for automatic selection or use an empty list for no exterior strips. \
         A wall type's `framing` (a framing type's name, null for none) frames every wall of it: one of its structure layers \
         must be marked `framed` (its layers' `framed: true`, one at most), and that layer is kept as thick as the framing \
         type's `depth`. A framing type (see `frame`; all mm, every field optional, a new one starting from 2x4 at 16\" for a bearing wall) has \
         `spacing` (406.4; the grid's stud centres apart), `layout` (start | end | centre: where the grid is measured from along \
         the framed length), `thickness` (38: a stud's and a plate's), `depth` (89: how deep a stud is across the wall; a \
         wall type framed with it has its framed layer kept this thick), `material` (null: the structure layer's), `bottom_plates` (1), `top_plates` (2), `kings` and `jacks` (1 each \
         side of an opening), `window_rough` [25, 13] and `door_rough` [50, 41] (what the rough opening adds to the opening's \
         width and on top of its height), `headers` ([{up_to: 1250, depth: 184, plies: 2}, {depth: 235, plies: 2}]: the first \
         whose `up_to` holds the rough opening's width is used, `plies` side by side on edge, or `flat: true` laid flat as wide \
         as the layer: a partition's [{depth: 38, flat: true}]), `sill_plates` (1), `corner` (three_stud | two_stud | none), \
         `tee` (studs | none), `blocking` (heights over the wall's base of rows of flat blocking, []) and `stock` (the lengths a \
         cut list picks from, shortest first); for a floor (its joists `spacing` apart, `thickness` thick and as deep as its \
         type's structure layer), `rim` (true: a rim joist along each edge the joists end on), `lap` (0: joist pieces butt on \
         the centre line of a beam or wall they're cut over; more, each runs that far past it, at most halfway to the next, \
         and every other piece lies a thickness over, side by side), `bridging` (0: none; else the longest a joist runs between rows of solid blocking, 300 \
         or more), `trimmers` (2, 1 to 3: plies of trimmer each side of an opening and of header across each end) and \
         `under_partitions` (true: a pair of joists under each wall standing on the floor along its joists); for a roof (its \
         rafters `spacing` apart up each slope, `thickness` thick and as deep square to the slope as its type's structure \
         layer), `rim` (a sub-fascia along each eave), `lap` (where a rafter longer than the longest `stock` is spliced over \
         walls or beams, into the fewest pieces that stock holds and of those the split whose longest piece is shortest), \
         `bridging` and `trimmers` as a floor's, and `ridge` (true: a ridge board where two slopes meet at a \
         ridge, the rafters stopping at its faces). Fields given replace the type's; others are kept. \
         A room type may name a `floor` type and a `ceiling` type (null, none; a new project's Standard has neither): each of its \
         rooms then has a floor (its top `floor_offset` mm over the room's level, 0) and a ceiling (its underside \
         `ceiling_offset` mm over it, 2600) of its own, made when the room is bounded and kept along its boundary at the walls' \
         faces after every command, wherever the project measures rooms (`room_area`); a room not enclosed keeps the ones it has \
         as they are until it is enclosed again, and a frozen room's stay as it was frozen. At the centre lines that is a second \
         boundary found for each level a command changes. See `room_finish`. A room type's `colour` ([red, green, blue], or null \
         for none) fills its rooms on plans and styles their spaces in IFC. A curtain panel's type is a `thickness`, a \
         `material` and an `offset` from the grid's plane toward the exterior. A mullion's is a `width` along the wall's face, a `depth` \
         across it, a `material`, and `offset_x` along the face and `offset_y` toward the exterior, both from its centre. A corner mullion's \
         is the same with `rotation`, degrees from the wall that holds it toward the other, `auto_rotation` to add half the corner's turn to it, \
         which keeps a rotation of 0 square to the corner's diagonal at any angle, and its offsets from the two walls' grid planes. A column's, a structural column's or \
         a footing's type is a `width` by `depth`, or `round` (`width` across). A rectangular column may have up to 31 changes \
         in section. Set `steps` to [{from,width,depth},…] with increasing fractions of height above the base (0 < from < 1), \
         or [] to restore a single section. Dimensions are millimetres. A run (a beam, a pipe, a cable tray…) is also \
         made of a `material` of the library. Set `clear_section` to {diameter} for a round conduit or {width, depth, enclosure?:blind_box|lidded_box} \
         for a rectangular cable tray (mm), or null to clear it. Steel beam/structural-column types accept `profile` (IPE 80-600, HEA/HEB 100-600, \
         e.g. IPE 300) or `shape` I/H, U, L, T, RHS/SHS or CHS plus `width`, `depth` and plates. I/U/T take `web`, `flange`, \
         `radius`; L takes `thickness`, `radius`; RHS/CHS take `thickness` (CHS width is its diameter); `turned: true` turns \
         a section half round in its plane (a T's flange below, an inverted T). `shape: rectangle` \
         removes the profile. For a beam, `shape: outline` with `outline: [[x,y],…]` gives 3 to 512 section corners in mm, x to the left \
         along the beam and y up, without a repeated closing point. Width and depth default to the outline's extents and resize it \
         about its centre. Beam/structural-column creation auto-adds a catalogue type when its given name is absent. \
         Catalogue beams default to Metal. Schedules expose Profile, Section Area (cm²), Weight per Metre (kg/m), Weight (kg; \
         assumes steel at 7850 kg/m³). A wall type may have `layers` [{function?: structure|\
         substrate|thermal|membrane|finish, material?, thickness}, …] from its exterior side in: it's as thick as they are, \
         its core from its first structure layer to its last, and a new `thickness` goes to its structure. A ceiling type may \
         have `grid`: its square tiles' width, mm, which reflected ceiling plans draw (0, none); a railing type, `height` (its \
         rail over what it runs along) and `spacing` (its balusters' centres, 0 for none). Floor, roof, ceiling and toposolid \
         types may have `layers` too, from the top down; a layer's `material` is one of the library's (see `material`). A \
         toposolid type's `thickness` is how thick its toposolids are. An opening surround (see `opening_surround`) has \
         `outside` and `inside` ({layers: how many turn into the jambs from that face in, never the core, thicknesses?: [mm | null, …] \
         of each in the return, as in the wall where null or left out, depth?: mm in from the face, null as far as the frame}) and \
         `lintel` ({material, height, bearing: mm past the masonry each side, depth?: mm from the core's inner face, null all of \
         the core}, or null for none), `head` (true: the layers turn under the head too; the lintel then lies \
         level on the thicker returns, and the opening goes up to it on the other side), `inner_reveal` ({widen: mm each side at the \
         interior face, shape?: \"splayed\", little by little from the frame, or \"straight\", at once behind it}, or null for none), \
         `omit_jambs` (true: nothing turns into the sides), `sill_return` (true: the layers turn under the opening too), `outer_sill` and `inner_sill` ({material, \
         thickness, overhang?: mm past the wall's face, sides?: mm into the wall past each jamb, slope?: mm it drops in each 100}, or \
         null for none; their top is the opening's bottom, and each takes the place of the object's own sill board on its side), \
         `subframe` ({material}: what the frame is fixed in, from the frame to the masonry, which the turned layers end against; or \
         null for none) and `fixed_hole` (true: the size of the door or the window is the \
         masonry's hole, and it is drawn and scheduled the smaller by what turns into it; false, as it starts: it keeps its size and \
         the hole is the larger)",
        edit_type,
    ),
    edit_files(
        "material",
        ui_msg!("Materials"),
        "{name, color?: \"#rrggbb\" | [r, g, b], transparency?: 0-100, reflectance?: {ambient, diffuse, specular} | null, \
         density?, building?: {priority?: 0-999, finish?, code?, …} | null, \
         cut?, cut_color?, cut_background?, cut_background_color?, surface?, \
         surface_color?, surface_background?, surface_background_color?, texture?: {kind?, size?: [w, h], angle?, offset?: [x, y], path?, \
         image?, use_alpha?: bool} | null, cut_image?: {size?, angle?, offset?, path?, image?} | null, surface_image?: (the same) | null, \
         parameters?: {name: value | null}, rename?, duplicate?: new name, delete?: true} a material of the project's \
         library, created or changed: its colour in shaded 3D \
         views, its `transparency` there (percent of what lies behind it that shows through, 0 opaque; the starter Glass has 70), \
         the pattern its cut shows in plans and sections (where a layer is wide enough to hold it), and the one its \
         surfaces show at its size in the building (a floor's top in plan, a ceiling's underside in its ceiling plan). Patterns: \
         none, solid, diagonal, crosshatch, horizontal, vertical, grid, brick, concrete, insulation, or the name of one of the \
         project's fill patterns (see `fill_pattern`), kept while the material shows it and renamed with it. Its `texture` is what its \
         surfaces look like in the 3D view, over its colour, a tile of it `size` mm across and up, turned `angle` degrees and \
         moved `offset` mm: a pattern drawn in code, `kind` brick, block, boards, concrete, plaster, tile, roof, fabric, metal \
         or insulation (at its natural size unless `size` says); or `image`, a picture: the PNG, JPEG or WebP file at `path`, taken \
         into the project (up to 1024 px a side), or one the project holds (`image`, its id from `inspect`). Set `use_alpha` to true \
         to combine the PNG's opacity with the material's transparency in shaded 3D views (default false). A null texture \
         takes the texture away. `reflectance` stores the ambient, diffuse and specular reflection of a finish as independent whole \
         percentages from 0 to 100. Supply all three initially, then edit individual values or clear the group with null. \
         A material is a surface (how things look) until `building` makes it a building material, what a layer is built of: \
         its `priority`, 0 to 999, says which goes through where elements meet, the higher one, and a surface has none. Its colour, \
         texture and surface patterns are those of the surface `finish` names; leave `finish` out and the material keeps its look, as a \
         new surface named after it. The rest: `code`, `foreground` (a pen, 1-255) and `background` (a pen, 0 none, -1 paper) of its cut, \
         `orientation` project, element or layer, `manufacturer`, `description`, `classification`, `collisions`, `conductivity`, \
         `heat_capacity`, `embodied_energy`, `embodied_carbon`. Fields left out stay as they are, and null makes it a surface again. \
         `cut` and `surface` are the foreground patterns, drawn in `cut_color` and `surface_color` (null, the \
         drawing's ink); `cut_background` and `surface_background` are the patterns behind them, of the same names (`none` or null \
         for none), in `cut_background_color` and `surface_background_color`. `cut_image` and `surface_image` are image fills: a \
         picture its cut or its surfaces show in place of both their patterns, a tile of it `size` mm across and up (a metre across \
         by default), turned `angle` degrees and moved `offset` mm, as a texture's: the PNG, JPEG or WebP file at `path` (up to 8 MB, kept \
         at up to 512 px a side) or one of the project's (`image`); null takes it away. `parameters` sets its values, null or \"\" taking one \
         away: the built-in Mark, Description, Class, Keywords, Comments, Manufacturer, Model, URL (text) and Cost (a number, 0 or more), \
         and project parameters for the `material` category (see `parameter`). `duplicate` copies it under a new name. `rename` \
         renames it, the layers using it following; `delete` takes it away, while no layer uses it. `inspect` lists the library and \
         the pictures",
        material,
        Files::Conditional,
    )
    .menu("Manage > Materials"),
    edit_files(
        "standard_color",
        ui_msg!("Standard Colors"),
        "{action?: list|create|import|remove, collection?, search?, code?, name?, file?, source?, replace?, path?} collections of named \
         colours, as near as a screen comes: `RAL` (RAL Classic, the default) and `CSS` ship with OpenArchiStudio, and each says its `source`. \
         `list` (the default) gives a collection's colours, those whose code or name holds every word of `search`, and the \
         `collections` there are. `create` (the default given a `code`) makes a material of colour `code`, solid on its surfaces and \
         where it is cut, named `RAL 3020 Traffic red` or `name`; one of that name already there is left as it is (`created` false). \
         `import` keeps the CSV `file` as the user's own collection named `collection`, for every project, never inside one: a row \
         is `code, name, #rrggbb` or `code, name, r, g, b`, with `source` saying where it is from and `replace` to replace one of that \
         name; `remove` takes one of the user's away. `path` is the file they are kept in; by default beside the user's favorites",
        crate::standard_colors::command,
        Files::Conditional,
    )
    .menu("Manage > Materials"),
    edit_files(
        "favorite",
        ui_msg!("Favorites"),
        "{action?: list|save|load|delete, kind?: material|object, name?, as?, replace?, path?} save objects with their materials and \
         textures to your personal library, or load a favorite into the project. Use as to choose another name and replace to \
         update an existing item. Title blocks are objects. The default action lists favorites",
        favorite,
        Files::Conditional,
    )
    .menu("Manage > Favorites"),
    edit_files(
        "shared_parameters",
        ui_msg!("Shared Parameters"),
        "{path, action?: list|create|add_group|add|load|export, group?, name?, guid?, kind?, of?, description?, visible?, \
         modifiable?, object?, instance?, under?, replace?} manages a native .oasshared file for object parameters. \
         List returns the groups, their parameters and the project objects using each GUID. Create writes \
         an empty file. To replace an existing file set replace. Add_group creates a named group. Add defines a parameter in a \
         group. Load attaches a parameter by name or GUID to an object, with its scope and heading, in one undo step. Export \
         writes shared parameters of the specified object or all project objects. A GUID must identify one name and kind. \
         File size is limited to 4 MiB",
        shared_parameters,
        Files::Write,
    )
    .menu("Manage > Shared Parameters"),
    edit(
        "paint",
        ui_msg!("Paint"),
        "{id | ids, face?, material} paints a face of the elements with a material of the library: its \
         colour and texture show in the 3D view over what their types are made of. `face`: a wall's `exterior` or `interior`, a \
         floor's `sides`, a floor's, roof's or ceiling's `top` or `bottom`, and `all` for a column, a component, a door, a window, a stair, a ramp or \
         a railing; without it, every face the elements have. `material` null takes the paint off",
        paint,
    ),
    edit(
        "parameter",
        ui_msg!("Project Parameters"),
        "{name, kind?: text|number|integer|length|area|volume|angle|yesno, categories?: [wall|floor|ceiling|roof|door|window|room|\
         column|component|stair|ramp|railing|railingrail|railingpost|railingbaluster|railingpanel|mass, …], sets?: {category: property set name|null}, classification?: {system, \
         edition?}|null, rename?, delete?: true, description?, group?, read_only?: bool, scope?: instance|type, dictionary?: null, \
         vary_by_group?: bool} a project parameter: a value of its kind each element of its \
         categories may have of its own, set with `modify {id, params: {name: value}}`, or, `scope` type, each of their types, \
         set with `type_parameter`. Rooms, stairs, ramps and masses have no types. Made a type parameter, its elements' values \
         are wiped (answers `wiped`); made an instance parameter, each type's value is copied to its elements (`copied`). \
         (Lengths in mm, areas in m², volumes in m³, angles in degrees, yes or no as true or false.) Off a category, that \
         category's elements lose their values of it; deleted, every element does; renamed, they follow it, as schedules, their \
         formulas, filters and tags do. `sets` names the IFC property set a category's values go in (an import keeps the one \
         they came in; none: `Project Parameters`); `classification` makes a text parameter a classification system's codes, \
         which IFC holds as classification references. `group` (a built-in or custom heading) and \
         `read_only` are how Properties shows it. `dictionary` null makes one from a dictionary a project parameter again. \
         With `vary_by_group` true, a grouped element's value is its own in each group, \
         set with `modify` without Edit Group; false (the default, Values are aligned per group type) makes it the group type's, \
         changed in Edit Group, and turned back to false each group's members take their type's value (answers `aligned`). \
         `parameter_list` lists them",
        parameter,
    )
    .menu("Manage > Project Parameters"),
    other(
        "parameter_list",
        ui_msg!("Parameter List"),
        "{} every project parameter with its id, GUID, whether it is shared (from a dictionary), its settings and what uses it \
         (values, schedules, view filters, tags, calculated fields); the dictionaries in use and the category mapping kept",
        crate::parameters::list,
    ),
    edit(
        "parameter_batch",
        ui_msg!("Parameter Batch"),
        "{ops: [{op?: set, …`parameter`'s params} | {op: delete, name} | {op: duplicate, name, as?} | {op: rename, names: [..], \
         prefix?, suffix?, find?, replace?}], dry_run?: true} several changes to project parameters, all or none and one undo step. \
         A duplicate is a parameter of its own, with its own GUID; its values don't come with it. `dry_run` says what would be done \
         and changes nothing",
        crate::parameters::batch,
    ),
    edit_files(
        "parameter_import",
        ui_msg!("Import Parameters"),
        "{path, dry_run?: true, map?: {their category: ours | null}, categories?: [..], resolve?: {name: same|separate|skip}, \
         scopes?: {name: instance|type}, names?: [..], replace_categories?: true, skip_conflicts?: true} parameter definitions from a .xlsx \
         or .csv table (columns GUID, Name, Kind, Categories, Group, Description, Instance/Type, User Modifiable) or a .oasparams \
         dictionary. Answers each row's status: `create`, `modify`, `existing`, `conflict` or `skip`, with notes; `dry_run` \
         stops there. A row is matched by GUID first, so it follows a rename; one of a name taken by another GUID is a conflict until \
         `resolve` says `same` (the file's GUID means that parameter from now on), `separate` (it comes in as `name 2`) or `skip`. \
         The file's categories are matched by name, and `map` settles the ones listed as `unmapped` and is kept \
         with the project; `broad` lists those that land on a wider category (all components). `categories` is for rows that name none. \
         A file adds categories unless `replace_categories`. A conflict stops the import unless \
         `skip_conflicts`. No element's values come from the file",
        crate::parameters::import,
        Files::Read,
    ),
    other_files(
        "parameter_export",
        ui_msg!("Export Parameters"),
        "{path, names?: [..], definitions?: [..], name?, version?} the project's parameters, those named, or the `definitions` given, to a .xlsx or .csv table or a .oasparams \
         dictionary (with its `name` and `version`). Definitions only, not values",
        crate::parameters::export,
        Files::Write,
    ),
    other_files(
        "dictionary",
        ui_msg!("Parameter Dictionary"),
        "{path, name?, version?, add?: [{name, kind?, description?, group?, categories?, guid?, read_only?, scope?: instance|type}], \
         names?: [project parameters], merge?: [paths], remove?: [names or GUIDs], skip_conflicts?: true} makes or changes the \
         dictionary file at `path` (.oasparams); the project isn't changed. A definition with a GUID the file has replaces it; a new one \
         gets a GUID; another GUID under a name the file has stops it unless `skip_conflicts`. `merge` takes in other files of any kind \
         `parameter_import` reads. A change counts up its `revision` and dates it `changed`. `version` is a label of the team's own. \
         Answers what the file now holds",
        crate::parameters::dictionary,
        Files::Write,
    ),
    edit_files(
        "dictionary_mount",
        ui_msg!("Load Parameter Dictionary"),
        "{path} or {name, remove: true}: a dictionary's file loaded in the project, which remembers it and saves it as part of the \
         project; several can be. Nothing comes into the project until `parameter_import`. A dictionary moved is found by its GUID, and \
         takes its new path; another dictionary of a name already loaded is refused. `remove` is refused while a parameter comes from it",
        crate::parameters::dictionary_mount,
        // The dictionary's file, read when `path` names it; `remove` reads none.
        Files::Conditional,
    ),
    edit(
        "parameter_merge",
        ui_msg!("Merge Parameters"),
        "{from, into, overwrite?: true} parameter `from`'s values, and the schedules, filters, tags and formulas that name it, moved to \
         `into`, of the same kind; `from` goes, and files holding its GUID mean `into` from then on. Elements holding both with different \
         values stop it unless `overwrite` takes `from`'s",
        crate::parameters::merge,
    ),
    edit(
        "parameter_purge",
        ui_msg!("Purge Parameters"),
        "{dry_run?: true} takes out the project parameters nothing uses (no value, schedule, view filter, tag or calculated field); \
         answers the names",
        crate::parameters::purge,
    ),
    edit(
        "object_parameter_transfer",
        ui_msg!("Transfer Object Parameters"),
        "{from, to: [objects], names: [..], prefix?, suffix?, find?, replace?} copy object inputs and their formula dependencies. Existing names are skipped and listed",
        crate::parameters::object_transfer,
    ),
    edit(
        "object_parameter_add",
        ui_msg!("Add Object Parameters"),
        "{objects: [..], inputs: [{name, kind?: length|number|angle|yesno|material|linestyle|fillpattern|text, instance?: true, value?, formula?, group?, \
         definition?: GUID}]} add inputs to all selected objects in one step. A variant inherits the default until it sets its own value. \
         Use definition to link a dictionary or project parameter. Existing names are skipped and listed",
        crate::parameters::object_add,
    ),
    edit(
        "type_parameter",
        ui_msg!("Type Parameter Values"),
        "{category, type, values?: {parameter: value | null}, copy_to?: type} or {object, variant, ...}: a type's values of the project's \
         type parameters (scope `type`), which every element of the type reads; null takes one away. `copy_to` gives another type of \
         the same category the values this one has. With neither, answers the values it has",
        crate::parameters::type_parameter,
    ),
    other(
        "classification_systems",
        ui_msg!("Classification Systems"),
        "{system?: uniclass|omniclass|uniformat|masterformat|nbr15965|coclass|cci|nlsfb|cobie} the classification systems OpenArchiStudio \
         knows: their tables, which parameters each fills, whether those are each element's or each type's and why, how a code is \
         written; COBie's fields. No table is shipped: the user loads the edition they hold with `classification_table`. Also \
         answers the tables loaded and the parameters bound to them",
        crate::classification::systems,
    ),
    edit_files(
        "classification_table",
        ui_msg!("Load Classification Table"),
        "{path, system, table?, name?, edition?, prefix?, dry_run?} a classification table read into the project from its .csv or \
         .xlsx (columns by heading: Code or Number, Title or Description, Parent optional; or the first two), kept in the project. \
         `table` is the system's key (Ss, Pr, 23, 3E…); `system` custom with a `name` loads a table of your own. A file holding \
         several tables is cut to the one asked (`prefix`, by default the key when its codes begin with it). Again with a newer \
         edition replaces it: `dry_run` says what it adds, removes and retitles. {name, remove: true} takes it out",
        crate::classification::load_table,
        Files::Read,
    ),
    edit(
        "classification_parameters",
        ui_msg!("Load Classification Parameters"),
        "{system, tables?: [keys], scopes?: {key: instance|type}, categories?: {key: [categories]}, cobie?: {Type: table, Space: \
         table}, sheets?: [Type, Component, Space], dry_run?} a system's parameters made in the project, with the same GUIDs in every \
         project, and bound to its tables: each table's `<table> Number` and `<table> Title` (Uniclass Ss Number…). COBie's fields \
         are made by sheet, and its Category fields take codes from the tables `cobie` names, written code: title. A table's scope \
         and categories are the system's own unless given (`classification_systems` says why each is)",
        crate::classification::make_parameters,
    ),
    edit(
        "classify",
        ui_msg!("Classify"),
        "{assign: [{target, table? | parameter?, code | null}], dry_run?} codes written from the tables: `target` is an element's id \
         or GUID, or a type's GUID; a type parameter's code goes on the element's type. The code must be in the table its parameter \
         is bound to, and its title is written with it from the table. All or none: `dry_run` says what each would write and what \
         can't be",
        crate::classification::classify,
    ),
    other(
        "classification_brief",
        ui_msg!("Classification Brief"),
        "{tables?: [names], rows?: unclassified|all, elements?: [ids], candidates?: 60, files?: true} what an AI agent is handed to \
         classify the project: one row per type (per element for a table of each element's) with its category, object, type, \
         materials, levels, hosts, sizes and count, and for each table and category the codes most like them; its instructions and \
         the JSON Schema of the answer. Read the answer back with `classification_answer`, then write it with `classify`",
        crate::classification::brief_command,
    ),
    other(
        "classification_answer",
        ui_msg!("Read Classification Answer"),
        "{answer} an agent's answer (`{rows: [{key, table, code, confidence, reason}]}`, as JSON or the text holding it) checked \
         against the project: what can be applied, with what each holds now, and what can't and why. Nothing is written",
        crate::classification::answer_command,
    ),
    other(
        "classification_check",
        ui_msg!("Check Classification"),
        "{table?} for each parameter a table fills: how many of its elements or types are classified, which aren't, and which hold \
         a code the table doesn't (after a new edition)",
        crate::classification::check_command,
    ),
    edit(
        "project_info",
        ui_msg!("Project Information"),
        "{name?, number?, client?, address?, status?, issue_date?, author?, organization?, organization_description?, building?, \
         params?: {parameter: value | null}}: the project's information. Each field is text (`\"\"` \
         empties it; only `address` has lines, by `\\n`); `name` is the project's name. `params` sets its values of the project \
         parameters for category `project` (null takes one away), as `modify` does on its element. With nothing, answers what it holds: \
         {id (none until something is set), name, the fields, params}. Sheets' title blocks show the number, client, status and issue \
         date; IFC writes the status as the project's phase, the building's name and address, and the rest in property sets",
        crate::project_info::project_info,
    )
    .menu("Manage > Project Information"),
    edit_files(
        "object",
        ui_msg!("Load Object"),
        "{name?, id?, names?, category?, inputs?: [{name, kind?, value?, instance?, formula?, group?, shared?}], \
         locals?: [{name, kind?: material|linestyle|fillpattern, formula}], variants?: {name: {input: value}}, body?: [form], plan?: [symbol], parts?: [{name, object}], \
         placements?: [{object, variant, at?, offset?, angle?, values?}], options?, operation?, connectors?, adaptive?, \
         ref_planes?, ref_lines?, dimensions?, ifc?, rename?, delete?, dry_run?, path?, definition?, overwrite?: no|version|version_and_values} \
         With no arguments list objects. With name alone return the editable OAS source in object, evaluated values and warnings. \
         Define an object or edit the supplied fields. Use id for a permanent library ID and names for translated display names. \
         Lengths are millimetres and angles are degrees. `locals` name formulas that forms, symbols and later locals share, \
         worked out anew for each variant and instance and never listed as inputs; one of kind `material`, `linestyle` or \
         `fillpattern` chooses what forms are made of or symbols are drawn in by `if(test, one, other)`, each of the two an input of \
         that kind, another choice or 0 for none. A plan symbol's `fill` or \
         `dot` with mask: true is blank paper over the symbols before it and what lies under the object. A component symbol's `pen` is a \
         number of the view's pen set, 1 to 255, or a formula of one; any other is the element's own. Its `style` (a line style, for \
         its line pattern) and its fill's `pattern` name one of the project's or such an input or choice. A component's fill takes \
         fixed: true for a pattern that lies by the project's axes, and `ground`, what is under the pattern: a pen, -1 for paper, \
         0 for nothing. A fill may have `circles` alongside `rings`. Each circle has centre [x,y] and a positive radius, \
         numbers or formulas. Use rings: [] for circles alone. A component's text takes at, height, value, align?, valign?, angle?, \
         wrap?, text_type?, size_mode? (type, paper or model) and runs? for character formatting. Fields in value may read an input or \
         a local with a number format such as {Width:%6.1}. Use form, symbol, parameter, dimension, ref_plane or ref_line to patch one item \
         and delete_form, delete_symbol, delete_parameter, delete_dimension, delete_ref_plane or delete_ref_line to remove items. \
         Load .oas by path or pass an OAS record as definition. Preview with dry_run. \
         Use object_export to write .oas or .oaslib, \
         object_place to insert a variant and object_edit to change individual or shared values",
        edit_definition,
        Files::Conditional,
    )
    .menu("Manage > Object Editor"),
    edit(
        "symbol_set",
        ui_msg!("Load Symbol Set"),
        "{set: iec60617, names?: en|nl|fr} loads a set of objects drawn as plan symbols: `iec60617` (`arei`, its old name, \
         still works) is IEC 60617's graphical symbols as the Belgian AREI/RGIE prints them (Table 2.23: switches, sockets, \
         light points, appliances, sources, domotics, protection), 54 objects, switches in the switch category, sockets in \
         outlet, luminaires in lighting and the rest generic. Switch, Push button, Socket, Heater and Water heater are \
         parametric, their variants types; the others have one type `Standard`. The socket and the large appliances \
         (washing machine, tumble dryer, dishwasher, refrigerator, freezer) have 3D forms and a power connector; the rest are \
         symbols only. Every object has instance parameters `Circuit` (text) and `Show Circuit` (yes/no), a label beside the \
         symbol, and `Label Position` (0 right, 1 above, 2 left, 3 below), and `Symbol Offset X` and `Symbol Offset Y` (mm, \
         0), which move the plan symbol and its labels off the component's point in its own axes (x along it, y to its left, \
         flipped when mirrored) while its 3D forms, connectors and point stay; switches also `Circuit 2` and `Show Circuit 2`; \
         appliances drawn with a lead have `Lead` (0 none, 1 left, 2 right, 3 up, 4 down). `names` is the language of their \
         names, English, Dutch or French as the source prints them; as given none, French in a French project, Dutch in a \
         Dutch one and English otherwise. An object the project has by that name stays as it is, so loading twice changes \
         nothing; the reply lists `loaded` and `kept`. Place them as components",
        symbol_set,
    ),
    edit(
        "component",
        ui_msg!("Component"),
        "{object, variant?, at: [x,y], level?, angle?, offset?, mirrored?, values?: {parameter: value}, adaptive?: {frames: {number: {origin,x,y,z}}, context?}, host?: {level: name|id} | \
         {plane: name|id|GUID} | {face: {element: id|GUID, face: exterior|interior|top|bottom}}} an object variant placed, the first by default: at a point on a level, turned `angle` degrees \
         counter-clockwise, `offset` mm up from the level (none: the object's Default Elevation, unless work plane-based), and \
         with `mirrored` flipped across its own x axis; `values` sets its instance parameters (`modify` merges into them, a null \
         resetting one to its default). A work plane-based object may go on a reference plane (`host` `plane`, Place on Work \
         Plane): `at` [x, y] is taken straight onto the plane, [x, y, z] along its normal (an upright plane needs it), `offset` \
         is its Offset from Host along the normal, `level` its Schedule Level (by default the highest level at or below it); \
         it follows the plane when the plane moves, upright or, if Always Vertical is off, tilted with the plane (a plane \
         turned about the vertical turns it too). Or on a face (Place on Face): a wall's `exterior` or `interior` side, `at` \
         [x, y, z] taken to its nearest point there; a floor's, a ceiling's or a roof's `top` or `bottom`, `at` [x, y] taken \
         straight onto it (a roof's slope or a shaped floor's plane under it); it follows the face when its host moves, turns, \
         or changes slope, thickness or type, goes with a floor, a ceiling or a roof moved or copied, and is deleted with its \
         host; one its face no longer reaches stays on the face's plane, with a warning. Always Vertical keeps it plumb on \
         every face; else it stands out along the face's normal (hanging from an underside), and on a wall's side `angle` \
         turns it from the face's level direction, so it turns with the wall. An \
         adaptive object is placed by its points (`adaptive`, else the object's test placement) and takes no `host` \
         plane",
        work_plane::component,
    )
    .menu("Architecture > Component"),
    edit(
        "flip",
        ui_msg!("Flip"),
        "{ids: [wall | stair | door | window, …], hand?, facing?, cycle?} turns walls round about their location lines: \
         their exterior sides go to the other side, their doors and windows stay where they are. A stair climbs the \
         other way: from where its top was, down the same runs, landings and winders, to where its foot was. A door or a window in \
         `ids` turns over as `hand` (the hinge) or `facing` (the side it opens to or faces) says, or by `cycle`: `hand` steps a \
         door's four Opens positions, `facing` turns its face, `auto` turns each opening by what it can flip (a swing door's hand, a \
         window's face); a sliding or fixed door flips nothing. One call is one Undo step. Returns {flipped: [id,…], states: {id: \
         {hand, facing}}}",
        flip,
    ),
    edit_files(
        "drawing_update",
        ui_msg!("Update Drawings"),
        "{action: list | update | auto | manual | store | unlink, ids?: [id or GUID,…], stored?: bool, path?: string, view?: id} \
         list shows placement status and update mode. Other actions require selected placements. \
         update can relink one placement to a file or view. Manual mode stores a drawing in the project. \
         store chooses whether to embed it. unlink embeds a linked image and removes its file link",
        drawing_update::drawing_update,
        Files::Conditional,
    ),
    edit(
        "solid_operation",
        ui_msg!("Solid Element Operations"),
        "{action: apply | list | remove, targets?: [id or GUID, …], operators?: [id or GUID, …], ids?: [id or GUID, …], \
         operation?: subtract | subtract_up | subtract_down | intersect | union, surface?: operator | target} \
         apply adds an operation for every target and operator in order. Surface defaults to operator. \
         list and remove filter by operation and by target and operator together, or by either end with ids. \
         Only list may omit all filters. Returns count and links with target and operator IDs",
        solids::solid_operation,
    ),
    edit(
        "modify",
        ui_msg!("Modify"),
        "{id | ids: [id,…], …fields} change fields as `elements` shows them, of one element or several; `level` and `top_level` may be names. \
         For a door or window, change `sill_anchor` with {level}, {offset}, {level, offset} or null for the wall base. A reference change alone keeps its height. \
         `join: false` on a wall or a run turns off its joins: its ends stay square and it neither stretches with its neighbours nor pulls \
         them. A wall given another `location` keeps that line where it is and moves across it; with \
         `keep: body` it stays where it is and its line moves across it instead. \
         A filled region's, a floor's or a toposolid's model pattern is set by `pattern_origin` [x, y], plan mm, where its lines start, and \
         `pattern_angle`, degrees counter-clockwise (both shown by `elements`); to put a pattern line of one on a reference \
         line, Model::align_pattern gives the `pattern_origin` that does. A sheet's `orientation` is landscape or portrait: \
         portrait swaps its paper's width and height, and the views on it keep their paper coordinates. A floor's, a \
         ceiling's, a roof's or a shaft's outline it sets is held to what `floor` says of it. For a footprint roof with \
         individual pitches, changing `slope` requires \
         `roof_slope_mode`: `inherited` keeps explicit edge pitches, `all` changes every defining edge to the new pitch (upright edges \
         and inheritance markers stay). If that moves the shared eave datum, the first call refuses with the signed change in mm; \
         repeat with `allow_eave_change: true` only after accepting that height change. No mutation or history on refusal. \
         A plan's (a level's or a plan view's) `view_range` merges \
         {top?, cut?, bottom?, depth?: mm, absolute_limit?: mm or null, top_from?, bottom_from?, depth_from?: associated|above|below|project_zero|unlimited|{stories: n}|{level: \
         id|GUID}}: each plane an offset over the level it is measured from (the plan's own, the next up or down, one \
         named, project zero, or no limit). A signed story count is 2 to 32767 above for the top or negative below for bottom and depth. \
         The cut plane follows the plan's own level. A top of null from its own level means the level above. \
         The optional absolute lower limit is measured from project zero for elements with symbol.absolute_limit. \
         The planes must run top ≥ cut plane ≥ bottom ≥ view depth where they are. A viewport's `angle` is its turn on the \
         sheet, absolute degrees counter-clockwise about its middle (0 to 360); with `ids`, a warning says when the turned \
         view or its title reaches past the paper",
        modify,
    ),
    edit(
        "match_properties",
        ui_msg!("Match Properties"),
        "{from: id, ids: [id,…]} gives the elements in `ids` the type of `from` (and, for components, its object). \
         Only elements of `from`'s category take it, the rest come back in `skipped`. Returns {modified, skipped}",
        match_properties,
    ),
    other(
        "pick_up_settings",
        ui_msg!("Pick Up Parameters"),
        "{from: id or GUID} reads an element's settings, as Archicad's eyedropper does: {category, settings}. They are its type (an \
         object and its `variant`), its values of parameters, and what else its category sets: a wall's `location`, \
         `reference_offset`, `slant`, `room_bounding`, `base_offset`, `top_offset`, `height` and `top_storeys` (how many storeys up its \
         top is, null at a height of its own); a door's or a window's `sill`; a filled region's pens. Where it is, its shape, what it is \
         attached to, its Mark and its Element ID are not among them. Changes nothing",
        pick_up_settings,
    ),
    edit(
        "transfer_sets",
        ui_msg!("Element Transfer Settings"),
        "{sets: {name: {omit?: [type|height|elevation|reference|appearance|properties|layer|surround|construction], tools?: {category: [omitted groups]}}}} replaces the project's custom transfer sets. A tool list overrides the common list. Built-ins are all, keep_dimensions, appearance and properties",
        transfer_sets,
    ),
    edit(
        "inject_settings",
        ui_msg!("Inject Parameters"),
        "{ids: [id,…], from: id or GUID | category, settings: {…}, set?: name} gives elements the settings of another, as Archicad's syringe does: \
         those `from` has now, or `category` and `settings` as `pick_up_settings` returned them (leave out the settings to keep). Only \
         elements of the same category take them, the rest come back in `skipped`. A top linked to a level goes as many storeys up from \
         the element's own, or stands at the same height where there are none. A wall given another `location` keeps its line and moves \
         across it. `match_properties` gives the type alone. Returns {modified, skipped}; an element that had them all is in neither",
        inject_settings,
    ),
    edit(
        "pin",
        ui_msg!("Pin"),
        "{ids: [id,…]} pins elements where they are: `move`, `rotate`, `mirror`, `align`, `delete`, `flip`, `split`, \
         `corner`, `trim_extend`, `fillet`, `offset` with `copy` false and the detail line tools refuse them until `unpin`. \
         A pinned element is marked `pinned` in `elements` and kept in the file. Returns {pinned: [ids]}",
        pin,
    ),
    edit(
        "unpin",
        ui_msg!("Unpin"),
        "{ids: [id,…]} unpins elements that `pin` pinned, so they can be moved, drawn or deleted again; returns {unpinned: [ids]}",
        unpin,
    ),
    edit(
        "align",
        ui_msg!("Align"),
        "{id, reference: [[x,y],[x,y]], line: [[x,y],[x,y]], lock?: true, to?: id} aligns an element's picked line with a \
         reference in plan: turns by the smaller angle about the picked line's midpoint, then moves it onto the reference, keeping \
         its size. Doors and windows slide along their host wall; they cannot turn independently. With `lock`, \
         the line and the reference (of element `to`, else whatever has a line along it) are kept on one line after every \
         command, as a locked dimension keeps its length; refused when that can't hold with the other locks. Returns {aligned, \
         angle, by, line} (the picked line where it went), and the lock's id",
        align_element,
    ),
    edit(
        "arrange",
        ui_msg!("Align and Distribute"),
        "{ids: [id,…], align: left|right|top|bottom|center_horizontally|center_vertically | distribute: x|y|xy, view?: a plan, a section or \
         an elevation, ungrouped?: true} lines up a selection, as Archicad's Align and Distribute do. Each element is taken by the box \
         round it, in the axes of `view` (the model's plan unless given; x along a section or an elevation, y up it; a turned plan's as \
         it is turned). `align` left, right, top or bottom brings each to the edge of the one farthest that way; \
         `center_horizontally` centres them on a horizontal line halfway up the selection, `center_vertically` on a vertical one \
         halfway across. `distribute` keeps the two at the ends and spaces the centres of the others evenly between them: along x, along \
         y, or `xy`, on the line from the top left one to the bottom right one. A selection group goes as one thing (`ungrouped` takes \
         its members each by itself), a wall takes its doors and windows, and a door or a window only slides along its wall. They move \
         as `move` moves them. Returns {moved: [ids], skipped: [ids]}: `skipped` has no place or size to line up by (a level, a dimension)",
        arrange,
    ),
    edit(
        "dimension_value",
        ui_msg!("Dimension Value"),
        "{id, value, segment?, hold?: start|end|both|ref} types a length into an aligned or a linear dimension's segment (the \
         first unless told), as a click on its number does: with `hold` `start` (the default), the segment's first reference \
         stays and its second moves along the dimension so the segment is `value` mm; with `end`, the second stays and the \
         first moves; with a reference {id, face?, point?}, that one stays and the other moves; a locked segment is locked \
         at it, and the other locks hold, or it is refused. For an equal dimension, `start` and `end` name its own first and \
         last reference, and every segment becomes `value` (the far end moves); `both` keeps both ends and takes only the \
         value they already divide into evenly. One wall's own length (its two ends) resizes it: both ends free or both \
         joined move evenly, one joined moves its free end; its thickness, a door's or window's width and a column's size \
         are their type's and are refused. Returns {id, moved, by, values}",
        dimension_value,
    ),
    edit(
        "move",
        ui_msg!("Move"),
        "{ids: [id,…], by: [dx, dy] | [dx, dy, dz], view?, end?: start|end} A `dz` raises what moves (lowers it, below none): \
         its offset from its level takes the rise, a door's or a window's sill, a level's elevation (a level moves only up or \
         down, and what stands on it with it); what has no height of its own (annotation, grids) moves in plan only. With a \
         section/elevation `view`, `by` is [along, up]: moves \
         its annotations in drawing coordinates, straight-wall openings in their host (refusing motion off the host), levels up \
         or down, unhosted non-adaptive components in world coordinates, and model groups along the view only (a group has no height of \
         its own to rise by). Other model kinds and `end` are refused in this mode. \
         Without `view`, moves elements in plan; walls joined to a moved wall stretch to stay \
         joined, and doors and windows slide along their walls. With `end`, only that end of one wall, one run or one grid \
         moves (a grid's other end stays, and it keeps some length). One \
         section or elevation takes `end` as the part its grips in plan move: `line` (the line it starts at, the way it \
         looks), `start` or `end` (an end along the line, while it is cropped), `far` (its far clip, changing `depth`) and, \
         an elevation, `mark` (its mark alone, anywhere: past its reference it turns round and its line comes over)",
        move_elements,
    ),
    edit(
        "wall_length",
        ui_msg!("Wall Length"),
        "{id, value} gives one wall a length, as a temporary dimension beside it types one: both ends free or both joined \
         move evenly, one joined moves its free end alone; a curved wall keeps its turn, its end moving along its chord. \
         Returns {moved, by, length}",
        wall_length,
    ),
    edit(
        "copy",
        msg!("Copy"),
        "{ids: [id,…], by: [dx, dy] | [dx, dy, dz]} copies elements, with the doors and windows of copied walls, `dz` mm higher \
         (lower, below none) as `move` raises them; a level is copied only up or down, as a new level that much higher, named \
         after it. Returns the copies' ids",
        copy,
    ),
    other(
        "copy_to_clipboard",
        msg!("Copy to Clipboard"),
        "{ids: [id,…], view?} Copy to Clipboard (Ctrl+C): elements of any view (with the doors and windows of copied \
         walls, a stair's railings) kept as text for `paste`, here or in another OpenArchiStudio. `view` is the one they're copied in \
         (a level's plan, a plan view, a section, an elevation, a sheet or a 3D view), which a paste by hand measures from. \
         Levels, sheets, viewports, views and schedules can't be copied and are left out. Returns {clipboard, count, left_out}; \
         the session keeps the text for a `paste` without `clipboard`",
        copy_to_clipboard,
    ),
    edit(
        "cut_to_clipboard",
        msg!("Cut to Clipboard"),
        "{ids: [id,…], view?} Cut (Ctrl+X): `copy_to_clipboard`, and the elements deleted, in one step. Returns \
         {clipboard, count, left_out, deleted}",
        cut_to_clipboard,
    ),
    edit(
        "paste",
        msg!("Paste"),
        "{clipboard?, mode?, view?, at?: [x, y], by?: [dx, dy], levels?: [level,…], level?, views?: [view,…]} Paste \
         (Ctrl+V) of what `copy_to_clipboard` kept (or the text `clipboard` gives, from another OpenArchiStudio), into `view` (the open \
         one: a level's plan, a plan view, a section, an elevation, a sheet or a 3D view). `mode`: `manual` (Paste from \
         Clipboard, the default with `at` or `by`): moved `by`, or with its middle `at`, in the view's terms (a plan's x and y; a \
         section's along and up, the height taking model elements to the nearest level; a 3D view's x and y, with `level` the \
         level model elements go onto, else their own); `current_view`: view-specific \
         elements where they were in theirs, model elements onto the plan's level; `same_place`: where they were, on their \
         levels (by name or height in another project); `levels`: model elements onto each of `levels`, at the same place and \
         height over the level; `views`: view-specific elements into each of `views`; `picked_level`: model elements onto \
         `level`. `view` `{3D}` is the default 3D view, made if need be. Between views that look the same way (two plans, parallel sections) a view-specific element keeps its place \
         in the model; between others, its place in the view. A door or window copied without its wall goes into a wall there; \
         a tag, a dimension or a railing without what it names, measures or follows is left out. Returns {ids, left_out}",
        paste,
    ),
    edit(
        "rotate",
        ui_msg!("Rotate"),
        "{ids: [id,…], about?: [x, y], angle, copy?} turns elements about a point by `angle` degrees, counter-clockwise; walls \
         joined to them stay joined, and doors and windows turn with their walls. A viewport turns on its sheet about its own \
         middle (or `about`), its title staying horizontal; it is never copied or mirrored, and it turns apart from model \
         elements, though with the sheet's own notes it may",
        rotate,
    ),
    edit(
        "change_level",
        ui_msg!("Change Base Level"),
        "{ids: [id,…], level} puts each element on `level` where it stands: its base offset (or its offset) takes up the \
         difference between the two levels, so nothing moves; a top tied to a level stays tied to it, and an unconnected \
         height stays as tall. For what stands on a level and has an offset from it: walls, floors, ceilings, roofs, \
         columns, footings, beams and the other runs, stairs, rooms, shafts, masses, toposolids, unhosted components and \
         railings, point clouds. Doors and windows (their wall's level), hosted components and group members are refused. \
         Returns {changed}",
        crate::relevel::change_level,
    ),
    edit(
        "mirror",
        ui_msg!("Mirror"),
        "{ids: [id,…], axis: [[x, y], [x, y]], copy?} mirrors elements across the line through two points; mirrored doors \
         and windows face the other way; a viewport is turned, not mirrored",
        mirror,
    ),
    edit(
        "scale_elements",
        ui_msg!("Scale"),
        "{ids: [id,…], about: [x, y], factor} makes annotation, CAD drawings, images and PDFs `factor` times their size \
         about `about`, which stays, in the terms they're drawn in (a plan's x and y; a section's or an elevation's along \
         and up). Detail lines and filled regions (their arcs' and circles' radii too), a repeating detail's path, a \
         dimension's line, a CAD import's units and an image's or a PDF's width; patterns and what a type or an object draws \
         keep their size. Model elements are scaled in plan, about `about` in plan, so a floor plan grows or shrinks \
         whole; their heights and levels stay. Walls (joined ones stay joined), grids, reference planes, room \
         separators, property lines, beams, pipes and the other runs, and floors, ceilings, roofs, shafts, toposolids and \
         masses by their outlines and sketches, `factor` times as big; rooms where their points go. Objects, columns \
         and footings go where their points go and keep their size; doors and windows go along their walls, selected \
         with them, as far along as the walls grow, and objects on a wall's side too; stairs and ramps move whole, \
         their railings with them; sections' and elevations' lines are scaled as grids are. Text, tags, spot \
         dimensions, groups, levels, rebar, links and viewports are left out, each with why; with nothing left to scale it is refused. `factor` is from 0.001 to 1000. Returns {scaled, \
         left_out: [{id, why}]}",
        scale_elements,
    ),
    edit(
        "corner",
        ui_msg!("Trim/Extend to Corner"),
        "{ids: [a, b], keep?: [[x, y], [x, y]]} trims or extends two walls, or two detail lines (lines or arcs), to meet where \
         their lines (or circles) cross; `keep` is a point on the part of each to keep",
        corner,
    ),
    edit(
        "offset",
        ui_msg!("Offset"),
        "{id, distance, toward: [x, y], copy?} a detail line drawn again `distance` mm beside itself on the side `toward` is, \
         arcs round the same centres, an ellipse or a spline as a spline through points within 0.05 mm of the true offset \
         as a copy (the default), or with `copy` false moved",
        offset,
    ),
    edit(
        "trim_extend",
        ui_msg!("Trim/Extend Single Element"),
        "{boundary, ids: [id, …], keep: [[x, y], …]} trims or extends each detail line of `ids` (lines and arcs) to where it \
         meets `boundary` (a detail line, a wall's location line or a grid), keeping the part of each its `keep` point is on. \
         Select one or more elements",
        trim_extend,
    ),
    edit(
        "split",
        ui_msg!("Split"),
        "{id, at: [x, y]} splits a wall or a detail line in two at `at`: a wall's doors and windows go with their part; a \
         detail line of any shape splits where it passes nearest `at` (a spline by its control points exactly, one through \
         points into two through points within 0.05 mm of it), and a closed one (a circle, a whole ellipse, a closed \
         polyline) opens there instead, into one that starts and ends at `at`",
        split,
    ),
    edit(
        "join_polyline",
        ui_msg!("Join into Polyline"),
        "{ids: [id, …]} joins detail lines of one view, lines, arcs and polylines that meet end to end, into one polyline in \
         the first's line style (closed when they come round); the first keeps its id, the rest are deleted, and a dimension \
         that measured one of the rest loses that reference (and is deleted, left with fewer than two): the reply's `notes` \
         say which",
        join_polyline,
    ),
    edit(
        "fillet",
        ui_msg!("Fillet Arc"),
        "{ids: [a, b], radius} rounds the corner where two straight detail lines, or two straight walls, meet (or would, \
         extended) with an arc of `radius` mm, in the first's line style or of the first's type: each is cut back to the arc",
        fillet,
    ),
    edit(
        "vertex",
        ui_msg!("Add/Delete Vertex"),
        "{id, at: [x, y], delete?} a detail line (a polyline, or a spline of either kind) with a vertex more where it passes \
         nearest `at` (a spline by its control points gains a control point and keeps its shape exactly), or with `delete` \
         one fewer: the corner, control point or point passed through nearest `at`; `at` is within 100 mm of the line (of a \
         vertex, to delete one), or it is refused",
        vertex,
    ),
    edit(
        "edit_contour",
        ui_msg!("Edit Contour"),
        "{id, node?: [x, y] | edge?: [x, y] | polygon?: [[x,y],…], action?, to?: [x, y], value?, all?} Use `add_polygon` or \
         `subtract_polygon` with a polygon to extend or cut a sketch, including holes. Otherwise edits a contour where it stands, as the plan's action \
         panel does: a floor's, a ceiling's, a roof's footprint's, a shaft's, a shell's or a filled region's outline and holes, a detail line, \
         a wall's location line, a beam's or another run's line, a room separator, a railing's own path, a toposolid's, a mass's or a property line's \
         outline (whose edges stay straight), or a morph's hard edges as the plan has them (what stands over a node or an edge goes with it). `node` is a point within 100 mm of a corner (or of an arc's middle or a circle's centre), `edge` one \
         within 100 mm of an edge; without either it lists the nodes and the edges, each with its `actions`, and without `action` those of \
         that one. At a node: `move_node` to `to`; `fillet` (rounds the corner) and `chamfer` (cuts it as far back along both edges), \
         through `to` or by `value` mm, `all` for every corner of the outline; `remove_node`. At an edge: `offset_edge`, moved \
         beside itself through `to` or by `value` on its side, the edges it meets drawn out or cut back; `add_node`, put there and moved to `to`; \
         `curve_edge`, an arc through `to` or of radius `value` on its side; `tangent_edge`, tangent from the nearer end towards `to`; \
         `straighten_edge`; `offset_all`, every edge of the outline as \
         far. A wall's corner is rounded where one straight wall meets it, and a node added splits it. Returns what the change made and \
         its `value`, mm: the radius, the cut or the distance",
        edit_contour,
    ),
    edit(
        "convert_spline",
        ui_msg!("Convert Spline"),
        "{id} a detail line that is a spline through points becomes the same curve by its control points, exactly; one by \
         its control points becomes a spline through points within 0.05 mm of it",
        convert_spline,
    ),
    edit(
        "explode",
        ui_msg!("Explode Polyline"),
        "{id} takes a detail line that is a polyline apart into a line or an arc for each segment, in its view and style; \
         the first keeps its id.",
        explode,
    ),
    edit(
        "delete",
        ui_msg!("Delete"),
        "{ids: [id,…], keep_finishes?} deleting a wall deletes its doors and windows, deleting those their tags; a view takes its notes and \
         spot elevations, and what a spot elevation reads takes it; dimensions lose what's deleted. A room takes the floor and \
         the ceiling connected to it (see `room_finish`), unless `keep_finishes`: then they stay, as ordinary ones",
        delete,
    ),
    edit(
        "line_pattern",
        ui_msg!("Line Patterns"),
        "{name?, segments?: [{dash: mm} | {space: mm} | \"dot\" | {dot_length: mm} | {offset: {length, count, distance}} | {wave: {length, frequency, amplitude}} | {zigzag: {length, frequency, amplitude}} | {text: {length, size, text}} | {symbol: {length, strokes: [[[x,y],[x,y]], …]}}, …], model_size?: bool, rename?, delete?: true} a line pattern of the project's: \
         1–32 graphic segments, each 0.05–100 mm on paper, or up to 100000 mm in the model with model_size. Offsets have 2–9 lines spaced symmetrically; frequency is cycles per segment, 0.1–100; \
         amplitude and spacing are mm. Text uses bundled IBM Plex Sans, size is maximum capital height (shrinks to fit length), \
         1–256 single-line characters, following the curve. All graphics preserve the centerline. A project starts with Dash, Long Dash, Dot, Dash Dot, Hidden and Centre; Solid is a line with \
         none. `rename` renames it, the line styles using it following; `delete` takes it away, while no style uses it. \
         Without `name`, it lists every pattern",
        line_pattern,
    ),
    edit(
        "line_style",
        ui_msg!("Line Styles"),
        "{name?, pen?, color?: \"#rrggbb\" | [r, g, b], pattern?: name | \"Solid\", rename?, delete?: true} a line style of \
         the project's: the pen (0, a hairline, to 16) its lines draw in, their colour (black unless told) and \
         their line pattern. A new one needs `pen`; one changed keeps what it isn't given. A project starts with Hairline, \
         Thin Lines, Medium Lines, Wide Lines, Hidden Lines, Centre Lines and Overhead Lines. `rename` renames it, the lines \
         drawn in it following; `delete` takes it away, while no line is drawn in it. Without `name`, it lists every style",
        line_style,
    )
    .menu("Manage > Line Styles"),
    edit(
        "fill_pattern",
        ui_msg!("Fill Patterns"),
        "{name?, target?: drafting|model, lines?: [{angle, spacing, origin?: [x, y], shift?, dashes?: [mm, -mm, …]}, …], \
         drawn?: scale | null, coverage?: fraction | null, bitmap?: [eight row bytes] | null, \
         paint?: {kind: linear|radial|image, source?, picture?, size?, angle?} | null, rename?, delete?: true} a fill pattern of the project's: families of parallel lines, each at \
         `angle` degrees through `origin`, its lines `spacing` apart and each `shift` along from the last, whole or dashed \
         (`dashes`: a dash's length, a space's as a negative one, 0 a dot); no lines, it fills solid. A drafting pattern's \
         lengths are mm on paper, the same at any scale; a model pattern's mm in the building. A project starts with Solid \
         fill, Diagonal Up and Down, Crosshatch, Diagonal Crosshatch, Horizontal, Vertical, Sand, Brick 225 x 75 and Tile 300. \
         `rename` renames it, the region types filling with it following; `delete` takes it away while no type uses it. \
         `drawn` is the scale (1 : n, its n) of the view one made of lines (`make_fill_pattern`) was drawn in: such a one given \
         a new `target` and no `lines` is rescaled, a drafting one being the drawing on paper at that scale; null forgets it. \
         A bitmap has eight rows from the top, high bit on the left. Its ink fraction determines print coverage. \
         Without `name`, it lists every pattern",
        fill_pattern,
    )
    .menu("Manage > Fill Patterns"),
    edit(
        "make_fill_pattern",
        ui_msg!("Make Fill Pattern"),
        "{ids, from: [x, y], to: [x, y], name, target?: model|drafting} a fill pattern made of the detail lines `ids` (all of \
         one view): the rectangle between corners `from` and `to` (in the view's terms) \
         is the tile the pattern repeats, and what of the lines lies outside it is cut off. Each line becomes a family that \
         runs on into the next tiles' copies of itself; one at a slope that never meets itself again is turned to the \
         simplest slope within 0.25° that does (else the nearest, at most 48 tiles across or up). A model pattern (the \
         default) is as drawn; a drafting one is the drawing on paper, at the view's scale. The tile is 0.05 to 100000 \
         each way, and holds at most 256 lines. It returns the pattern's `name` and the `pattern`",
        make_fill_pattern,
    ),
    edit(
        "make_line_pattern",
        ui_msg!("Make Line Pattern"),
        "{ids, from: [x, y], to: [x, y], name} a line pattern made of the detail lines `ids` (all of one view), as          `make_fill_pattern` makes a fill pattern: the line from `from` to `to` (in the view's terms) is one repeat, the lines          drawn along it are its dashes and the gaps between them its spaces. Lines that overlap are one dash, one shorter than          0.25 mm on paper is a dot, what runs past the repeat is cut off, and a line more than 2% of the repeat off it is          refused. The pattern starts with its first dash or dot, its lengths on paper at the view's scale, at most 32 pieces.          It returns the pattern's `name` and the `pattern`, which a line style then names",
        make_line_pattern,
    ),
    edit(
        "linework",
        ui_msg!("Linework"),
        "{view?, id, at: [x, y], style? | invisible?: true, remove?: true} Linework: the edge of element `id` that a \
         plan (`view`, a level's or a plan view; the lowest level's by default) draws nearest `at` (within 200 mm), drawn in \
         that view only in line style `style`, or not at all with `invisible`; `remove` takes the Linework nearest `at` off \
         that edge again (one edge, even where another lies within reach; where that edge has none, the nearest entry within \
         reach on an edge the element no longer draws, one a call). A view holds at most 2000 edges. It returns the \
         edge, `from` and `to`, or with `remove` how many were `removed`",
        linework,
    ),
    edit_files(
        "import_fill_patterns",
        ui_msg!("Import Fill Patterns"),
        "{path | text, replace?: false} the fill patterns of a PAT file, from the file at `path` or \
         as `text`: each `*Name` and its families of lines, in mm unless the file says `;%UNITS=INCH`, drafting unless a \
         pattern says `;%TYPE=MODEL`. A pattern the project already has is left as it is unless `replace`; one that can't \
         be a pattern (no lines, an offset of 0, dashes that are all spaces, too many families) is left out. A file is read \
         up to its first 2000 patterns. It returns those `imported`, those `left_out` (the first 100, each with why) and \
         `left_out_count`, all of them",
        import_fill_patterns,
        Files::Read,
    ),
    other_files(
        "export_crosscheck",
        ui_msg!("Export Cross-Check"),
        "{path?} the project's levels, walls (by their centre lines), floors, shafts, doors, windows and rooms as plain \
         numbers in mm for external comparison \
         (compare_crosscheck): written to `path`, or returned as `description` without it",
        export_crosscheck,
        Files::Write,
    ),
    other_files(
        "compare_crosscheck",
        ui_msg!("Compare Cross-Check"),
        "{path? | text?} another tool's numbers of the project export_crosscheck described, a table `kind,id,quantity,value` \
         (rooms' enclosed, area_m2, perimeter_m; walls' length_m, openings; floors' area_m2, volume_m3), from the file at \
         `path` or `text`, held against the project's own: how many were `compared`, those that `differ` (ours and \
         theirs), and those `only_ours` and `only_theirs`, the first 100 of each with their counts",
        compare_crosscheck,
        Files::Read,
    ),
    other_files(
        "export_fill_patterns",
        ui_msg!("Export Fill Patterns"),
        "{path?, names?: [name, …]} the project's fill patterns (those `names` says, else all but the solid ones, which a PAT \
         file can't hold) as a PAT file in mm, written to `path`, or returned as `text` without it",
        export_fill_patterns,
        Files::Write,
    ),
    edit(
        "filled_region_type",
        ui_msg!("Filled Region Types"),
        "{name?, foreground?: pattern | null, foreground_color?, background?: pattern | null, background_color?, masking?, \
         rename?, delete?: true} a filled region type of the project's: its foreground pattern over its background one, each \
         in its colour (\"#rrggbb\" or [r, g, b], black unless told), over the paper when `masking` (it hides what's under \
         it). A new one starts with none. A project starts with Solid Black, Diagonal Up, Crosshatch, Sand, Brick and Masking. \
         `rename` renames it, its regions following; `delete` takes it away while no region is of it. Without `name`, it \
         lists every type",
        filled_region_type,
    ),
    edit(
        "filled_region",
        ui_msg!("Filled Region"),
        "{sketch: [[[x,y],[x,y]],…], view?, ceiling?, type?, line_style?: name | null, foreground_pen?, background_pen?, border_pen?, overlay?} a filled region in a view (a plan, a section, an \
         elevation or a sheet, in its own terms; the lowest plan by default; `ceiling: true`, a plan's reflected ceiling plan): the loops its sketch closes into (see \
         `sketch`: any number of outlines, a loop inside one a hole, one inside that an island), filled as type `type` \
         (Solid Black unless told) says, its boundary in line style `line_style` (Thin Lines unless told; null, unseen: a \
         masking region's way). It draws over the model, under the annotation; edit its sketch with edit_boundary. A model \
         pattern starts at the region's `pattern_origin` and turns by its `pattern_angle` (see modify)",
        filled_region,
    ),
    edit(
        "create_group",
        ui_msg!("Create Group"),
        "{ids, name?, origin?: [x,y], level?, only?: model|detail} a group made of elements `ids`: all model elements make a \
         model group (walls with their doors and windows, floors, ceilings, roofs, rooms, columns, beams, pipes and the other runs, \
         stairs, ramps, railings, components on a level…), standing on the lowest level they name (or `level`); all of one view's \
         detail lines, filled regions, text notes and dimensions make a detail group in that view. Both kinds at once, or anything \
         else, are refused, saying what is in the way, unless `only` says which kind to make: then the rest (the other kind, what \
         no group holds, what is grouped already, and detail elements of other views than the first) is left out and listed as \
         `left_out`. So is what points at an element outside the group (a door without its \
         wall, a dimension to a line not grouped). They become type `name`'s members (Model Group 1 / Group 1… unless told) and \
         stay where they are as the members of one group of it, its origin the middle of them (or `origin`). A click on a member \
         picks the group, Tab the member (`Model::group_picks`). Returns {id, name, kind, members, left_out?}",
        crate::groups::commands::create_group,
    ),
    edit(
        "detail_group",
        ui_msg!("Place Detail Group"),
        "{type, at: [x,y], angle?, mirrored?, view?} a detail group of type `type` placed in a view (the lowest plan by \
         default): its members made there with their origin at `at`, turned `angle` degrees counter-clockwise, mirrored across \
         their x axis first when `mirrored`. Move, copy, rotate, mirror and delete take it whole; `ceiling: true` is refused: a \
         ceiling plan takes no detail groups yet. Returns {id, members}",
        crate::groups::commands::detail_group,
    ),
    edit(
        "model_group",
        ui_msg!("Place Model Group"),
        "{type, at: [x,y], angle?, mirrored?, level? | levels?: [level, …], flexible?} a model group of type `type` placed \
         with its origin at `at`, turned and mirrored as `detail_group`, on `level` (the lowest by default), or one on each of \
         `levels`. A member naming a level above the group's own names the level as \
         many storeys up from where it is placed. A group that isn't `flexible` is placed only where those storeys are as high \
         as its type's; a flexible one anywhere, its members' tops reaching the levels there. Returns {id | ids, members}",
        crate::groups::commands::model_group,
    ),
    edit(
        "repeating_detail",
        ui_msg!("Repeating Detail"),
        "{type, start: [x,y], end: [x,y], spacing, mirrored?, view?} detail group `type` repeated along the line from \
         `start` to `end`, every `spacing` mm from `start` (at most 2000 of them), each turned along the line. \
         Use for brick coursing, blocking, batt ties. A view draws up to 10000 group members in all (a \
         repeat places each member of the type again), so a type of 100 members repeats up to 100 times. `ceiling: true` is \
         refused: a ceiling plan takes no repeating details yet. Returns {id, count}",
        repeating_detail,
    ),
    edit(
        "ungroup",
        ui_msg!("Ungroup"),
        "{id | ids} each group's members as plain elements again, where they are; the group goes, its type stays. Returns {ids}",
        crate::groups::commands::ungroup,
    ),
    edit(
        "group_type",
        ui_msg!("Groups"),
        "{name?, kind?: model|detail, rename?, delete?: true} a group type (detail unless `kind` or the name says model): \
         `rename` renames it, its groups following; `delete` takes it away while none of it is placed. Without `name`, it lists \
         each kind's types with their members and how many are placed: {groups (detail), model_groups}",
        crate::groups::commands::group_type,
    ),
    edit(
        "exclude_member",
        ui_msg!("Exclude"),
        "{ids} members of groups taken out of their groups here: each element goes (a wall with its doors \
         and windows), and its group remembers it, never a change to its type; `restore_excluded` puts it back. Returns {excluded}",
        crate::groups::commands::exclude_member,
    ),
    edit(
        "restore_excluded",
        ui_msg!("Restore All Excluded"),
        "{id | ids} every excluded member of groups `ids` put back as their type has it. Returns {restored, ids}",
        crate::groups::commands::restore_excluded,
    ),
    Command {
        id: "edit_group",
        label: ui_msg!("Edit Group"),
        params: "{id} starts editing group `id`: its members change freely (one changed outside it is a \
                 conflict), and what is made meanwhile of its kind (in its view, for a detail group) joins it; `add_to_group` and \
                 `remove_from_group` add elements and take members out, `finish_group` makes its type what it now is and places \
                 every other group of it again, `cancel_group` puts the project back as it was. Returns {editing, members}",
        run: crate::groups::commands::edit_group,
        undoable: false,
        menu: None,
        files: Files::None,
    },
    other(
        "add_to_group",
        ui_msg!("Add to Group"),
        "{ids} in Edit Group: elements of the group's kind (and view) that join it at Finish. Returns {adding}",
        crate::groups::commands::add_to_group,
    ),
    other(
        "remove_from_group",
        ui_msg!("Remove from Group"),
        "{ids} in Edit Group: members that leave it at Finish, staying as plain elements; the same members of every other group \
         of its type go. Returns {removing}",
        crate::groups::commands::remove_from_group,
    ),
    edit(
        "finish_group",
        ui_msg!("Finish Group"),
        "{} ends Edit Group: the group's type becomes what the group now is (what was removed out, what was added in), and every \
         other group of the type is placed again. Returns {finished, members, removed, updated}",
        crate::groups::commands::finish_group,
    ),
    other(
        "cancel_group",
        ui_msg!("Cancel Group"),
        "{} ends Edit Group with the project as it was when it began; the steps meanwhile are forgotten",
        crate::groups::commands::cancel_group,
    ),
    other(
        "resolve_group",
        ui_msg!("Resolve Group Conflict"),
        "{fix: ungroup|new_type, command, params} runs `command` with `params` doing `fix` with every group it would change from \
         inside (an error starting `group conflict` refuses it otherwise): `ungroup` makes those groups plain \
         elements first, keeping the change; `new_type` makes each a group type of its own as it now stands (Create New Type). \
         One undo step, the command's. Returns what the command returns",
        crate::groups::commands::resolve_group,
    ),
    edit(
        "detail_line",
        ui_msg!("Detail Line"),
        "{view?, ceiling?, style?, and a curve: `points` [[x, y], …] (with `arcs`, each segment's turn in degrees counter-clockwise, \
         and `closed`), `start` and `end` (with `arc` degrees or a `through` point), `centre` and `radius` (a circle), \
         `centre` and `radii` [a, b] (an ellipse, with `angle` degrees and `span` [from, to] degrees for part of one), \
         `control` [[x, y], …] (a spline by its control points, with `knots`), or `fit` [[x, y], …] (a spline through them, \
         with `start_tangent` and `end_tangent`)} a detail line in a view, by name or id, in the view's own terms: a \
         level's plan (the lowest by default; plan mm; `ceiling: true`, its reflected ceiling plan), a section or an \
         elevation (along its line from its start, and up) or a sheet by number (paper mm). It draws in line style `style` (Thin Lines unless told), only in its view, and \
         goes with it. Optional `start_marker` and `end_marker` each take {shape: disc|circle|cross_circle|target|band|open45|closed30|filled15|left30|right45|slash60, size: paper_mm, pen: 1..255}. Use null to clear an end. With `insulation`, a width in mm, it draws as batt insulation along its curve; \
         with `centre_mark` true, a small cross marks the centre of its arcs, circle or ellipse; with `cloud`, an arc length \
         in mm, it draws as a revision cloud's scallops along it (outward round a loop, a scallop ending at each corner), of \
         `revision` (any text, a label kept with the cloud and listed by `elements`; nothing else reads it); a line is \
         insulation or a cloud, not both. An \
         arc, a circle or an ellipse lies within 1,000 km of the origin (an arc of 359.9999999999° is a circle of radius \
         5.7e14 mm, and is refused), and a polyline's arcs take no more than 8,192 points to draw within 0.25 mm: 10,000 \
         arcs of 175° are refused",
        detail_line,
    ),
    edit(
        "rename",
        ui_msg!("Rename"),
        "{id | view | level (+ plan) | schedule | sheet | object (+ variant)? | category, type; rename} renames a view, a level, \
         a schedule, a sheet, an object, variant or system type. Exactly one selector: `id` (a view, a \
         schedule, a sheet or a level), `view` (a name, an id, or `{3D}`/`3D`), `level` with `plan: floor|ceiling` (the level's \
         own plan, made a `PlanView` the first time it is renamed), `schedule` (a category every project has, or a schedule's \
         name or id), `sheet` (a number, an id or a name), `object` with optional `variant`, or `category` and `type`. \
         A sheet's name changes; its number stays. A built-in schedule, the default `{3D}` or a level's own plan is made an \
         element the first time it is renamed. Answers {kind, id?, from, to, created?}; one call is one Undo step, and a name \
         that is empty or already another's is refused without changing the project",
        rename,
    ),
    edit(
        "delete_type",
        ui_msg!("Delete Type"),
        "{category, type} or {object, variant?} deletes an unused type, object or variant. A category must retain a type \
         and an object must retain a variant.",
        delete_type,
    ),
    edit(
        "rename_type",
        ui_msg!("Rename Type"),
        "{category, type, name} or {object, variant, name} renames a system type or an object variant to `name`. \
         References follow the new name and the GUID stays the same. The name must be unique. \
         Text types and filled region types rename with `rename` on `text_type` and `filled_region_type`",
        rename_type,
    ),
    edit(
        "purge",
        ui_msg!("Purge Unused"),
        "{kinds?: [type|object|material|picture|filter|template, …], keep?: [{kind, name}, …], dry_run?} removes unused entries \
         and their unused dependencies. Defaults to types and objects. Each category keeps a type and each object a variant. \
         Copy entries from `removed` to `keep` to retain them and their dependencies. Use dry_run to preview the result.",
        purge,
    )
    .menu("Manage > Purge Unused"),
    edit(
        "line_weights",
        ui_msg!("Line Weights"),
        "{model?: [{scale, widths}, …], annotation?: [16 widths], reset?: true} the project's line weights, \
         what each pen draws on paper, mm. `model` gives, whole, the model's pens 1 to 16 at each of \
         its scales (1 to 32 of them, 1 : `scale`): a view draws its walls, doors, patterns and the rest of the model in the \
         column of the scale nearest its own (by how many times finer or coarser; the finer of two as near). `annotation` \
         gives the 16 pens that dimensions, tags, text, grids, levels and marks draw in, at any scale. Each width is 0.01 to \
         20 mm; pen 0 is always a hairline. `reset` goes back to what a project in its units starts with (the model's pens \
         wider at finer scales; at 1 : 100, pen 4 is 0.18 mm and pen 10 0.35 mm). Without any, it says what they are, each \
         scale named as the project's units name it, and `own` whether the project has set them. Under a built-in technical \
         standard they are read-only: `custom_standard` makes a copy where they are the project's to change",
        line_weights,
    )
    .menu("Manage > Line Weights"),
    edit(
        "halftone",
        ui_msg!("Halftone/Underlay"),
        "{fade?: 1..100} how far toward the paper halftone draws, percent: what Visibility/Graphics \
         marks Halftone, a linked model, and what a plan sees between its view range's bottom and its view depth (the \
         underlay), every line and fill of it lightened, still seen. 50, as a project starts, is halfway; 100 is the paper. \
         Without `fade`, it says what it is. Says `fade`",
        halftone,
    )
    .menu("Manage > Annotation Settings > Halftone/Underlay"),
    edit(
        "object_styles",
        ui_msg!("Object Styles"),
        "{categories?: {category: {projection?: pen, cut?: pen}, …}, reset?: true} the project's object styles, \
         the pen (0, a hairline, to 16) each model category draws its lines in where it is seen \
         (`projection`) and where a view cuts it (`cut`), in every plan and section; a view's Visibility/Graphics overrides \
         them. A category given keeps the pen it isn't given. The rest of an element's lines keep their own: a compound \
         wall's layers, a door's jambs, a stair's walk line. `reset` goes back to what a project starts with (cut pen 10 and \
         seen pen 4; a door's and a window's cut 6, a railing seen 6, a mass 4 both). Without either, it says each model \
         category's, `own` whether the project has set it apart. A door's and a window's subcategory `dooropening` and \
         `windowopening` (the swing, the opening lines) are rows too, drawing in their category's pens until given their own. Under \
         a built-in technical standard the categories it names are read-only: `custom_standard` makes a copy",
        object_styles,
    )
    .menu("Manage > Object Styles"),
    edit(
        "units",
        ui_msg!("Project Units"),
        "{length?: mm|cm|m|in|ft|ft-in, decimals?: 0..5|null, rounding?: 1..6|null, signs?: {positive: always|never, zero: signed|plain, suffix?: true|false, text?: string}|null, area?: mm2|cm2|m2|in2|ft2|null, volume?: mm3|cm3|m3|in3|ft3|null, slope?: deg|percent|null, mass_density?: kg-m3|lb-ft3|null, time?: s|min|h|null, speed?: m-s|km-h|ft-s|mph|null, currency?: string|null} how drawings, schedules and the desktop show lengths, and read typed ones: \
         millimetres, centimetres, metres, fractional inches, decimal feet, or feet and fractional inches (to 1/16\"); areas \
         in m², or ft² with inches and feet. The model, and every command, keep millimetres. `decimals` is how many places \
         after the point lengths show, in what the project's units allow: metres and feet 0 to 5, centimetres 0 to 4, \
         millimetres 0 to 3 (so 3 mm in metres can show as 0.003, not 0.00); null, or the fewest, is what drawings have always \
         shown (metres 2, centimetres 1, millimetres 0, feet 2). Inches and feet-inches show fractions of an inch: 0 is a whole inch, 4 a sixteenth. It is kept \
         with the project, and starts again at its fewest when `length` changes and no `decimals` comes with it. `rounding` rounds \
         before that: 1 to the nearest 10, 2 to 100, 3 to 1000 in the project's units (`10`, `100`, `1000`); null, not. Typed \
         lengths are read exactly whatever it is. `signs` is the sign of positives (`always` puts `+` before it) and of zero \
         (`signed` writes `±`); `suffix` puts the sign after the number, and `text` stands outside it, as Dutch \
         elevations write P+3000 before the number and 3000+P after it; absent leaves it, null resets it to what each kind of value has always shown. `area`, `volume`, \
         `slope`, `mass_density`, `time` and `speed` set each kind's own unit (`area` mm2, cm2, m2, in2 or ft2; `volume` mm3, \
         cm3, m3, in3 or ft3; `slope` deg or percent; `mass_density` kg-m3 or lb-ft3; `time` s, min or h; `speed` m-s, km-h, \
         ft-s or mph); `currency` is the symbol money is shown in; absent leaves one, null resets it to what the length units \
         imply. `format` sets one kind's own format: {quantity: length|area|volume|angle|slope|mass_density|time|speed|currency, \
         show_units?, positive?: always|never, zero?: signed|plain, suffix?, text?, suppress_trailing_zeros?, suppress_zero_feet?, digit_grouping?, \
         suppress_spaces?, symbol?}; null leaves a value. Says `length`, `decimals` (the places shown, null for inches and feet-inches), \
         `rounding`, `signs` (null when each kind keeps its own) and `display` (the other kinds' units and formats)",
        units,
    )
    .menu("Manage > Project Units"),
    edit(
        "room_area",
        ui_msg!("Area and Volume Computations"),
        "{at?: centre|finish|wall} where the project measures its rooms' areas, perimeters and IFC spaces, \
         at the walls' centre lines (`centre`, as a project starts), at their finish faces \
         (`finish`, the floor inside the walls: the área útil Brazilian codes ask for), or each wall as its own \
         `room_area` says (`wall`; a wall without one follows the last centre/finish setting). Rooms keep their points; only \
         their measured outline changes. IFC spaces carry both areas in Qto_SpaceBaseQuantities whichever is chosen",
        room_area,
    )
    .menu("Manage > Room Area Computation"),
    edit(
        "georeference",
        ui_msg!("Project Location"),
        "{crs?, eastings?, northings?, height?, rotation?, scale?, description?, geodetic_datum?, vertical_datum?, map_projection?, \
         map_zone?, clear?: true} where the project lies on a map, as IFC's map conversion to a projected coordinate reference \
         system: the CRS by name (an EPSG code, `EPSG:31983`; \"\" for none, a local grid) and what else is known of it, the map \
         point of the project's internal origin (`eastings`, `northings`, `height`, mm), how far the project's x axis is turned \
         from the map's east (`rotation`, degrees counterclockwise: true north east of project north) and a distance on the map \
         over the same in the project (`scale`, 1 as it starts; in plan only, heights stay true). It is the active site: \
         `location` names it and keeps others, and says it at the Survey Point. Any field makes one; what isn't given keeps its \
         value. `clear` takes it away. With nothing, it says it (null for none). A projected EPSG code this version knows is the \
         site's map system: it names itself as the description, and WGS84 (`convert_coordinates`, `location`'s `latitude` and \
         `longitude`) and a map unit other than the metre go through it. `search` (with `limit`, 20 by default) finds systems \
         whose code it is or whose name has all its words (`found`), and the countries and cities it names (`places`: \
         \"São Paulo\", \"paulo brasil\", \"Alemania\", accents aside), each with its `longitude`, `latitude` and the `systems` \
         surveys there use, the one to pick first: the national grid, the place's zone on the country's datum, the zone on WGS 84, \
         each with `why`; it changes nothing. \
         IFC import keeps the file's (moved with the model where the import brings it near the origin) and export writes it back as \
         IfcMapConversion to an IfcProjectedCRS in metres; the model's own coordinates and drawings don't move",
        georeference,
    ),
    edit(
        "language",
        ui_msg!("Project Language"),
        "{code?: en|pt|es|sv|cs|fr|de|nl|it|pl|vi|ru} the language the project's drawings speak (a stair's UP, a title block's SCALE, a \
         schedule's headings) and new names come in (levels, sections, elevations, sheets, rooms, schedules): English, Brazilian \
         Portuguese, Spanish, Swedish, Czech, French, German, Dutch, Italian, Polish, Vietnamese or Russian. What's already named stays named",
        language,
    )
    .menu("Manage > Project Language"),
    edit(
        "custom_standard",
        ui_msg!("Custom Technical Standard"),
        "{name?, like?, from_project?, set?, rename?, delete?: true, …fields} a technical standard of the project's own, which is \
         editable where a built-in one (NBR, ISO, ANSI, EU, JIS, UA) is read-only. Without `name`, it lists the project's standards and the \
         built-ins. A new one starts from `like` (a built-in code or one of the project's, ISO when none) and takes the fields given: \
         `region`, `governing_body`, `references`, `description`, `projection` (FirstAngle|ThirdAngle, or first|third), `default_units`, `sheets` (paper size: \
         {left, top, right, bottom, title_width, title_height, folding_marks}), `line_weights`, `object_styles`, `dimension_style`, \
         `dimension_type_name`, `dimension_type` (every setting of a project dimension type), `level_heads`, \
         `level_type_name`, `spot_elevations`, `spot_type_name`, `section_types`, `section_type_name`, `elevation_types`, \
         `elevation_type_name`, `text_types`, `text_type_name`, `annotation_objects`, `title_block_name` and `title_block` \
         (a title block's width, height, font, lines, texts and fields). A new one names its dimension, level head, spot \
         elevation, section, elevation, text types, annotation objects and title block after itself (… – Standard, \
         … – Level Head, … – Spot Elevation, … – Section, … – Elevation, … – Text 2.5, … – Section Head, … – Title Block). `from_project: true` starts it with the project's current pens, \
         object styles and types, \
         so switching to it changes no drawing. `set: true` makes it the project's standard and applies it. `rename` renames it, \
         everything that names it following; `delete` takes it away while the project doesn't follow it and no standard is based on it. \
         Editing the project's active standard writes its pens, styles and types back into both the standard and the project",
        custom_standard,
    )
    .menu("Manage > Technical Standards"),
    other_files(
        "custom_standard_export",
        ui_msg!("Export Standard"),
        "{name, path} writes a technical standard of the project's as a .oasstd file (JSON), to share or open in another project",
        custom_standard_export,
        Files::Write,
    )
    .menu("Manage > Technical Standards"),
    edit_files(
        "custom_standard_import",
        ui_msg!("Import Standard"),
        "{path, name?, set?, replace?} reads a .oasstd file into the project as a technical standard of its own: `name` renames \
         it, `replace: true` writes over one of the same name, and `set: true` makes it the project's standard and applies it",
        custom_standard_import,
        Files::Read,
    )
    .menu("Manage > Technical Standards"),
    edit(
        "standard",
        ui_msg!("Technical Standards"),
        "{set?: nbr|iso|ansi|eu|jis|<one of the project's>, adapt_all?: bool, adapt_line_weights?: bool, \
         adapt_object_styles?: bool, adapt_units?: bool, adapt_annotation_types?: bool, adopt_dimension_types?: bool} configures the project's technical standard \
         (NBR, ISO, ANSI, EU, JIS, UA — ДСТУ Б А.2.4-4:2009, or one of its own: `custom_standard` makes and edits those) and adapts line weights (pens), sheet \
         layouts, object styles, annotation types and units. A built-in standard is read-only in a project: its pens, object styles, \
         sheet margins and annotation types (level heads, spot elevations, section and elevation types, and text types) and the title block it owns \
         change only in a copy of the project's. `adopt_dimension_types` keeps the standard's dimension type in the project, gives it to \
         every dimension, level, spot elevation, section and elevation already drawn, and refuses another type while it is on; it keeps \
         its state unless given, so `standard {set}` alone changes no dimension. NBR includes NBR 16861, NBR 16752, NBR 17006, \
         NBR 17067, NBR 17068, and NBR 6492. The numbers each standard sets came with the contribution that added them and have not \
         been checked against the standards named. Without `set`, reports the current standard, whether it is read-only and where the \
         project differs from it, and the available standards",
        standard,
    )
    .menu("Manage > Technical Standards"),
    edit(
        "building_code",
        ui_msg!("Building Codes"),
        "{discipline?: architectural|structural|electrical|mechanical|plumbing, set?, amendments?: [code, …], keep_rules?: bool, \
         rules?: {section: {rule: value, …}, …}, stairs?: {…}, reset?: true|section, save?: name, delete?: name, amend?: code, \
         create?: name, over?: code} the project's \
         building code for one discipline (architectural where none is named), apart from its technical standard, which is about \
         drafting. A code is OpenArchiStudio's (`data/codes/`) or one of the project's own; its rules are grouped in sections (`code_rules` \
         lists them: stairs, ramps, rooms…; plumbing's fixtures, cold_water, drainage…). `set` chooses the base code and brings its \
         rules, unless `keep_rules` keeps the project's changes; `amendments` lays codes over it in the order given, the last \
         winning (a fire brigade's instruction over a standard, a member's document over its group's), each amending the base or \
         another amendment given. `rules` changes rules for the project (a state's or a city's numbers), each by its name in its \
         section, whole: a table is given whole; `stairs` is `rules.stairs`. With `amend` (one of the amendments held), `rules` \
         and `reset` change that amendment instead: one of OpenArchiStudio's becomes the project's copy under its name (reset whole, the \
         library's again), and a rule set to null leaves it. `create` makes an empty amendment of the project's own over the \
         base (or the code `over` names), which `amendments` then chooses. The architectural stairs' rules, mm: `riser` and `going` a new stair starts with; \
         `riser_min`, `riser_max`, `going_min`, `going_max`; `step_min`, `step_max` (two risers and a going); `width_min`; \
         `headroom`; `flight_rise_max` and `flight_risers_max`; `landing_rule` (`width`, `fixed` or `step`) and `landing_length`; \
         `winders`, `walk_line` (`centre` or `narrow_side`), `walk_line_offset`, `winder_going_min`, `winder_narrow_min`; \
         `nosing_min`, `nosing_max`; `open_risers`; `uniformity`; `handrail_min`, `handrail_max`; `guard_min`. `reset` takes the \
         project's changes away, all or a section's. `save`: \"name\" keeps the rules in force as a code of the project's own and \
         holds the project to it; `delete`: \"name\" takes one away (a project held to it keeps its rules; one holding a \
         utility's or a country's method is refused while the project is held to it). The editions of the \
         codes chosen are pinned: a newer edition in the library changes nothing until the code is chosen again \
         (`editions_gone` says where the library no longer has the edition pinned). Nothing is refused for breaking a rule: \
         `code_check` reports it. The reply gives the base `code`, `name`, `edition`, `references`, `note`, `amendments`, the \
         rules in force by section (`sections`), what the project changed (`changes`), `all` the codes it may choose, and for \
         the architectural discipline `stairs` and `changed` (the stair rules changed). Unless a code says it was `checked`, its \
         numbers are unchecked",
        building_code,
    )
    .menu("Manage > Building Codes"),
    other_files(
        "building_code_export",
        ui_msg!("Export Building Code"),
        "{path, discipline?, all?: bool, code?, name?} writes building codes as an XML file, to hand to another project or office: \
         the discipline's rules in force (base, amendments and the project's changes, each rule with its source), or the one \
         `code` names, or with `all` the five disciplines' in one file; `name` is what the file calls it (a code OpenArchiStudio has \
         needs another name to be read back). A <section> for each section, a <rule name value/> for each rule (mm), a table \
         as <rule name json/>",
        building_code_export,
        Files::Write,
    ),
    edit_files(
        "building_code_import",
        ui_msg!("Import Building Code"),
        "{path, name?, set?: bool} reads building codes from an XML file `building_code_export` wrote (one, or a file of all \
         five; or #386's stairs-only file, or one written by hand: <building-code name=\"…\"><stairs><rule name=\"riser_max\" \
         value=\"180\"/>…</stairs></building-code>) and keeps each as one of the project's own, under its name or, the first, \
         `name`. A rule the file leaves out is the code's it is based on (else the discipline's default), and what it holds that \
         this version doesn't know is listed as `left_out`. `set` holds the project to them: a base is chosen, an amendment laid \
         over it",
        building_code_import,
        Files::Read,
    ),
    other(
        "code_rules",
        ui_msg!("Building Code Rules"),
        "{discipline?, section?} the rules in force for a discipline (architectural where none is named), by section: each \
         `rule`, its `value`, where it comes `from` (the base, an amendment, the library where none of the project's codes has the \
         section, or the project), its `source` (the document, item and page) and its `kind` (requirement, recommendation, \
         practice, assumption, historical, forgiving). Each section says what `read_by` it (commands and checks) and whether it is \
         a `reference` only, which nothing checks yet",
        code_rules,
    ),
    edit(
        "site_climate",
        ui_msg!("Site and Climate"),
        "{rain_intensity?, rain_return_period?, thunderstorms?: AQ1|AQ2|AQ3, wind_speed?, ground_snow?, seismic_zone?, \
         frost_depth?, climate_zone?, altitude?, cooling_design?, heating_design?, sources?: {key: text}} the numbers a code's \
         maps give for the project's place, shared by every discipline: rainfall mm/h for its return period in years, basic wind \
         speed m/s, ground snow kN/m², frost depth mm, altitude m, outdoor design temperatures °C; `sources` says, for each, the \
         map or table it was read from. `null` takes one away. `storm_size` reads the rain and `dps_check` the thunderstorms \
         when they aren't given",
        site_climate,
    ),
    other(
        "code_check",
        ui_msg!("Check Building Codes"),
        "{ids?: [id, …]} where elements are outside the project's building codes: for each element (those in `ids`, else all) \
         that is outside a rule, its `id`, `category` and `findings`, each the `rule` broken, the element's `value`, the rule's \
         `limit` and a `message` saying what to change; `count` is how many in all; `room_area` compares the project's Room Area \
         Computation with the code's (`project`, `code`, `unit_boundary`, `agrees`, a `message`, and in `By Wall` the `walls` \
         counted each way). Stairs, ramps, doors and rooms today. It reads and never changes an element: what is outside a rule \
         is still built",
        code_check,
    ),
    edit(
        "stair_sketch",
        ui_msg!("Convert Stair to Sketch"),
        "{id} makes stair `id`, made by its runs, landings and winders, a stair drawn by hand: a `sketch` of its risers, each a \
         line where it is, the landings and winders the outlines of the treads after them. It looks as it did; from then on any \
         riser is moved by its ends (`modify` with `sketch`), and it has no `landings`. A spiral converts too, each tread its \
         wedge. One round an arc, or with a landing at its foot, isn't converted yet. With `back`: true, a stair converted \
         this way is made the stair it was again (what was done to its sketch since is lost)",
        stair_sketch,
    ),
    edit(
        "stair_opening",
        ui_msg!("Stair Opening"),
        "{id, headroom?} cuts the floors over stair `id` open where they leave less than the headroom over its steps (the \
         building code's, or `headroom` mm): a shaft through each such floor alone, round the steps short of it. The reply \
         names the `floors` and the `shafts` made; none when the stair has its headroom. The shafts are elements of their own: \
         they stay where they are when the stair changes, to be deleted and made again. `margin` (mm, 0 to 2000) makes each opening \
         reach that far past the steps all round",
        stair_opening,
    ),
    edit(
        "stair_solve",
        ui_msg!("Solve Stair"),
        "{id, lock?: [risers | tread | width | landings, …], apply?: n} the stairs nearest stair `id` that are inside the project's \
         building code, the one that changes least first: each a count of `risers` and their height `riser`, a `tread`, a `width` \
         and `landings`, with its `changes` said and the `findings` it would still have (none for one that fits; when none fits, \
         the nearest three). `lock` names what stays as it is. A stair already inside the rules answers `inside`: true and no \
         proposals. `apply`: n makes the stair the nth proposal",
        stair_solve,
    ),
    other(
        "stair_check",
        ui_msg!("Check Stairs"),
        "{ids?: [id, …]} where stairs are outside the project's building code (`building_code`): for each stair (those in `ids`, \
         else all) its `risers`, `riser` and `going` (mm), `step` (two risers and a going) and `findings`, each the `rule` broken, \
         the stair's `value`, the rule's `limit` and a `message` saying what to change; `count` is how many findings there are in \
         all. It reads and never changes a stair: one outside the rules is still built",
        stair_check,
    ),
    edit(
        "opening_surround",
        ui_msg!("Opening Surround"),
        "{category: door|window, type | object, variant?, surround: name | null} gives the doors or windows of a type an opening \
         surround, one of the project's (see `type` {category: opening surround}), or none: how the wall's layers turn into the \
         opening's jambs and the lintel over it. An object without `variant`: all of them. A door or a window may have its own \
         instead, its `surround` (a name; \"\" for none; null, its type's again). The opening keeps its size, and the wall's core \
         steps back by what turns in front of it. Plans, sections and 3D views show it; IFC doesn't yet. Straight, \
         upright walls with layers and rectangular openings only: others stay as they are",
        surrounds::opening_surround,
    ),
    edit(
        "frame",
        ui_msg!("Framing"),
        "{ids | id, type?, angle?} frames walls, floors and roofs: gives each wall's type (every wall of it), each floor and each roof a framing type (`type`, one of the project's, see \
         `type` {category: framing}; else the project's default: a new project has `2x4 @ 406` and `KVH 60x160 @ 625`, both of \
         Pine, and one with none is given `2x4 @ 406`), and \
         each floor its joists' direction where `angle` is given (degrees from +x, the way they run; none, square to the \
         floor's longest edge, spanning the short way; a roof's rafters run up each of its slopes, and a flat roof's square to \
         its longest edge). A wall's studs, plates, kings, jacks, headers, sills, cripples and blocking, a floor's joists, \
         rims, trimmers, headers and blocking, and a roof's rafters, ridge boards, rims, trimmers, headers and blocking, are \
         then worked out from it whenever they're asked for (`framing`), never stored: moving a window, an opening, a beam \
         under a floor or a roof or a wall on it, changing a height or a slope or editing the framing type changes them. A \
         framed wall is straight, of a wall type with a structure layer marked `framed` (the members stand in it, as deep \
         across the wall as the framing type's `depth`, to which the layer is set: 89 mm for 2x4s), and its headers' plies fit that layer; a framed floor is \
         flat (no slope, no edited shape) and of a floor type with a structure layer (its joists as deep as it is thick: 184 \
         mm for 2x8s); a framed roof is by footprint (not by extrusion, no edited shape) and of a roof type with a structure \
         layer (its rafters as deep square to the slope as it is thick: 235 mm for 2x10s); otherwise it's refused, saying \
         why. What the rules can't frame is framed more simply or left out, never without a warning: an opening with no room \
         for its kings, jacks, header and sill; a floor's or roof's opening too near its edge, another opening or its \
         trimmers (its joists or rafters end at it), a wall over one, a piece too short, nothing bearing them; a roof's hips \
         and valleys (no hip or valley rafter is made: the rafters end at them), a piece of rafter longer than the longest \
         stock that no splice over what bears it avoids. A floor's joists are cut over each beam or straight wall under it whose top is \
         within 10 mm of their underside; a roof's rafters rest on each wall and beam under them so (at either face of it, or \
         at its centre within that and half its width times the slope) and are cut only where longer than the longest stock: \
         over those supports into the fewest pieces it holds (each along the slope with its laps), of those splits the one \
         whose longest piece is shortest (ties: nearest the eave), or where none keeps to the stock the one whose longest \
         piece is shortest, each piece too long warned of. At a square corner of two framed walls the one of \
         the lower GUID runs through. `modify` {id, framing: name | null, framing_angle?} does the same for one floor or roof; a wall type's `framing` is \
         set with `type` {category: wall, name, framing}. Replies with \
         the walls, floors and roofs, the type, how many members they have and the `warnings`, each naming its host",
        crate::framing::frame,
    )
    .menu("Structure > Framing"),
    edit(
        "framing_system",
        ui_msg!("Framing System"),
        "{id? | name?, host?, path?, at?, envelope?, outline?, holes?, type?, kind: wall|joists|rafters|manual, rule?, generate?, members?} a \
         framing system, made or changed: the owner of a set of framing members (`framing_members`). `kind` says what it frames: a `wall` \
         system's `host` is a wall, a `joists` system's a floor, a `rafters` system's a roof (or a `path` between two points for joists \
         and rafters); a `manual` system has none. `host` and `path` are never both given. `at` is a manual system's plan point, \
         `envelope` its editable 3D box after its grips are dragged and `outline` its arbitrary plan contour; without either its \
         contour follows its host, path or members. `holes` are holes in an `outline` (simple rings inside it), with no members laid \
         in them. `rule` is what the framing is made to (`framing_type`, `spacing`, `thickness`, \
         `depth`, `header_height`, `openings`, `direction`, `offset`, `length`, `material`, `density`). `generate: true` works the rule \
         out into members: a framed host's computed studs, joists or rafters where it has one, else a grid across its contour at \
         `spacing` along `direction` (`x` unless `y`), which makes `manual` systems real too; its old `auto/` members that the rule no \
         longer lays are removed and hand-placed ones stay. `members` lists members already made. Returns the system's `id`, `guid`, \
         `name`, `kind`, `host`, `path`, `at`, `envelope`, `outline`, `holes`, `rule`, `members` and, with `generate`, `generated` \
         (`created`, `updated`, `removed`, `warnings`)",
        framing_system,
    ),
    edit(
        "framing_members",
        ui_msg!("Framing Members"),
        "{system?, host?, members: [{key, role, start, end, width, depth, plies?, plies_axis?, width_axis, depth_axis, material?, \
         density?, params?}, …], prune?: true} framing members made or changed by their keys, all in one undo step, up to 5000. Each \
         spec's `key` is unique within its system (or, with no system, within its manual group of the same host), and a member found \
         by key keeps its id and GUID while its geometry, section, role and material change; one not found is made. `system` names a \
         framing system, and the members join it; `host` names a wall, floor or roof (a system's own unless given); with neither, the \
         members are free. `prune` (only with `system`) removes the system's members whose keys aren't in the list. Returns `system`, \
         and the `created`, `updated` and `removed` counts, with `members` as {key, id, guid}",
        framing_members,
    ),
    edit(
        "unframe",
        ui_msg!("Remove Framing"),
        "{ids | id} walls (their types: every wall of each), floors and roofs framed no more: their framing type is left in the project",
        crate::framing::unframe,
    )
    .menu("Structure > Framing"),
    other(
        "framing",
        ui_msg!("Framing Members"),
        "{id} a framed wall's, floor's or roof's members and cut list, read and never built: {host, type, layer (the structure \
         layer's GUID), material, origin [x, y] (a wall's start; a floor's outline's first corner; a roof's first slope's), \
         x_axis (along the wall; the way the floor's joists run; up the roof's first slope), depth_axis (to its left), \
         members: [{key, role (bottom_plate, top_plate, stud, king, jack, cripple, header, sill, blocking; joist, rim, trimmer; \
         rafter, ridge), section [thickness, depth] of one ply as sawn (a rafter's depth square to its slope), plies, grain \
         (up, along or across: the way its length runs), length (the cut length: up an upright's longest edge, along a lying \
         one's slope, across one lying across), stock (the shortest stock length it's cut from; null, longer than all of \
         them), s [from, to] along x_axis from origin, across [from, to] to its left, z [bottom at s from, bottom at s to, top \
         at s from, top at s to], absolute, frame? {origin, x_axis} (a member not square to its host's frame, a rim along a \
         floor's skewed edge, every member of a roof in its slope's frame, up the slope: its s and across are in this frame)}], \
         cut_list: [{role, section, plies, length (to the mm), stock, count}], warnings; a wall's also edits (its members \
         edited by hand, `framing_member`: [{key, section?, plies?, excluded?}], laid over the members, which leave out the \
         excluded); a floor's and a roof's also supports \
         (the ids of the beams and walls bearing its joists or rafters) and span (the longest clear span of one between them, \
         in plan, mm); a floor's angle (the way its joists run, degrees); a roof's faces [{index, origin, x_axis, slope \
         (degrees)}], its slopes as framed}. Keys stay while what \
         they belong to does: a wall's grid studs `stud/<station>` (counted from the layout's origin), end studs `stud/start` \
         and `stud/end`, `corner/start`, `tee/<wall GUID>/0`, an opening's `<GUID>/king/left/0`, `<GUID>/header`, \
         `<GUID>/cripple/top/<station>`, plates `bottom_plate/<ply>/<start or the door GUID it follows>/<piece>` and \
         `top_plate/<ply>/<piece>` (ply 0 the lowest bottom plate, the highest top plate; one spliced at a stock length adds \
         `/<n>`, its pieces from 0), `blocking/<row>/<key of the stud it starts at>`, an opening's flats where a cripple would \
         be too short `<GUID>/blocking/top/<i>` and `<GUID>/blocking/bottom/<i>`; a floor's grid joists `joist/<station>/<piece>` (stations counted across from the layout's origin: \
         `start` the outline's least across, `end` its most), edge joists `edge/<edge index>/<piece>`, rims `rim/<edge \
         index>`, an opening's `opening/<index or shaft GUID>/trimmer/<left or right>/<ply>/<piece>` and \
         `opening/<…>/header/<start or end>/<ply>`, a pair under a wall `under/<wall GUID>/<0 or 1>/<piece>`, blocking \
         `blocking/<key of the line on its right, at less across>/<row>`; a roof's are a floor's under `face/<slope>/` (`rafter` \
         for `joist`: `face/0/rafter/<station>/<piece>`, `face/0/edge/<edge>/<piece>`, `face/0/rim/<edge>`), a ridge board \
         `face/<lower slope>/ridge/<edge>` (a rim or a ridge board spliced at a stock length adds `/<n>`); slopes are numbered as the roof's faces are, so an edit to its footprint that \
         changes how they meet may number them anew",
        crate::framing::query,
    ),
    edit(
        "framing_member",
        ui_msg!("Framing Member"),
        "{id, key | keys, section?, plies?, exclude?, reset?} a framed wall's members edited one by one (`framing` lists their \
         keys): `section` [thickness, depth] mm gives one ply another size and `plies` another number of plies; `exclude: true` \
         leaves the member out, `exclude: false` takes it back; `reset: true` drops its edits. A member keeps its place: an \
         upright one stays centred where it stood, along the wall and across it; a lying one stays centred across the wall, on \
         what it lies on (a top plate and a sill under what they lie under); nothing round it moves, and one that comes out \
         deeper than the structure layer or runs into another member is warned of. Each edit is kept with the wall by the \
         member's key and laid over the members whenever they're worked out, so the 3D view, plans, sections, the schedule, \
         the cut list and IFC take it; one whose member goes (a window moved away, the studs laid out again) sleeps until it \
         comes back. Replies with the members as `framing` gives them, the wall's `edits` and its `warnings`",
        crate::framing::edit::command,
    ),
    other(
        "timber_framing",
        ui_msg!("Timber Wall Framing"),
        "{wall, layer, window, spacing, thickness, depth, header_height} read the framing members and clear bays of a straight isolated wall. \
         Select its structural layer and one rectangular window by id or GUID. Supply lengths in mm. Dimensions are measured from the interior layer face. \
         Each xz rectangle [left,right,bottom,top] spans the layer depth. Keys are local to the returned wall and layer GUIDs.",
        crate::timber::query,
    ),
    other(
        "inspect",
        ui_msg!("Inspect"),
        "{brief?} levels, element counts, types, warnings and undo history, and how the project measures room areas \
         (`room_area`, `room_area_code`, `room_area_agrees`); with `brief` the library is its size only (`library`), not its \
         types, materials, objects, parameters and images, which is most of the answer",
        inspect,
    ),
    other_files(
        "render",
        ui_msg!("Render"),
        "{object?, variant?, mode?: 3d|plan|elevation, wall_thickness?, view?: a level's, section's or elevation's name or id, a sheet's \
         number, or {3D}, ceiling?, width?, height?, path?, \
         azimuth?, elevation?, eye_elevation?} preview an `object` by name or library ID with its `variant` (the first by default) in a \
         model of its own. Doors and windows use the thickest wall hosting that variant (200 mm if unplaced). Override with \
         `wall_thickness` in mm. Nothing of this project's \
         touched or left behind: `3d` (as seen from the south-east), `plan` (what its symbols draw) or `elevation` (front-on, \
         as seen from the north), a PNG as `pngBase64` or at `path`. Without it: a level's floor plan (with `ceiling`, its \
         reflected ceiling plan, looking up from 2300 mm), a section, an elevation, a sheet (at 5 px a paper mm), or the 3D view seen from \
         `azimuth` degrees round from east (counter-clockwise) and `elevation` degrees up (by default from the south-east, \
         30° up), fitted; in perspective (see `perspective`) through its lens, and with `eye_elevation` from an eye that high \
         (mm) looking at the same point, as a PNG (pngBase64), or written to a path: .png, .svg for a plan, .pdf for a sheet. A plan, section, \
         elevation or sheet that could not draw something as asked (a fill pattern too dense for the view, more ink behind \
         a region than is kept above it, or unsupported drawing lettering replaced with a question mark) says so in the reply's `notes`",
        render_view,
        Files::Conditional,
    ),
    edit_files(
        "schedule",
        ui_msg!("Schedule"),
        "{name?, category?, categories?, fields?, filters?, sort?, grouped?, template?, host?, level?, show?, path?} a schedule view \
         and its table: columns, rows, the `elements` each row lists, and totals (and a .csv file with a path, or an .xlsx workbook for a path ending .xlsx). A new one needs `name` and `category`: rooms, \
         doors, windows, walls, floors, ceilings, roofs, columns, structural columns, footings, beams, strip footings, components, \
         stairs, ramps, railings, levels or sheets; `structuralframing`, a row for each framing member a plugin materialized \
         (`framing_members`), with Host, Host Type, System, Role, Section, Length, Volume, Mass, Key, Level and Count; `framingmembers`, a row for each member of every framed wall (Host, Host Type, \
         Framing Rule, Role, Section as `38 x 89` or `2 x 38 x 184`, Length cut to the mm, Stock Length, 0 when spliced; Level, \
         Key, Count; grouped by Role, Section and Length it is the cut list); or `multicategory`, \
         a row for each element of \
         `categories` ([\"walls\", \"doors\"…]; none, every built one but rooms, levels, masses and sheets), with the fields they share \
         (Category, Object, Type, Level, Count, Width, Height, Length, Thickness, Area: a wall's length by its height, a door's \
         width by its height; Material: its type's structure layer's, a run's type's, an object's), each empty where its \
         category has none; `category` \
         alone reads its own (Room Schedule, Door Schedule, Window Schedule, Wall Schedule, Floor Schedule, Level Schedule, \
         Sheet List, each the project's once changed). `fields`: its columns, in order, each a field's name (`available` lists them: its \
         category's own, Count, project parameters, a component's object's parameters) or {name, formula?, kind?: \
         number|length|area|volume|yesno, heading?, total?, subtotal?, precision?}; with a formula, a calculated field worked out from the row's other \
         fields as an object's formulas are (lengths in mm, areas in m²; `Area * 120`); `total` sums it in a totals row. \
         Select one field for `subtotal` to add sums at each change in ungrouped rows. A subtotal has no element IDs. \
         `precision` rounds a number, area or volume to 0–6 decimal places in project units before summing. \
         `filters`: [{field, op: equals|not-equals|greater|greater-or-equal|less|less-or-equal|contains|not-contains|\
         begins-with|not-begins-with|ends-with|not-ends-with|has-value|has-no-value, value}, …], the elements all of them \
         keep (text in any case, numbers as the schedule shows them, an unset yes or no as no). `sort`: [field or {field, descending?}, …], in turn (its first column unless it says; Phase Created \
         and Phase Demolished in the project's order of phases, a phase never demolished after the last); \
         `grouped`, a row for each set of the sort fields' values: Count and totals summed, and a field whose values differ \
         left empty. Each one given replaces the last; `fields: []` goes back to its category's. `template` \"steel_list\" (the bars by host and \
         mark, with shape, count, length, total length and weight) or \"steel_summary\" (by level, grade and diameter) makes a schedule of \
         the project's bars, grouped, named in the project's language (`name` says otherwise): `host` (an element's id) and `level` (a name \
         or id) keep one host's or one level's bars, and put the host's id or the level's name in the default name; `show` is \
         `count`, `weight` or `both` (both) and takes the weight or the count column out; `fields`, `filters`, `sort` and `grouped` \
         given with it replace the template's. `template` \"materials_summary\" (`level` a level's name or id) makes a \
         schedule of beams, columns, structural columns, footings, strip footings and floors, by level and category, with their count, \
         volume, formwork area and rebar weight, each totalled, as `quantities` works them out; it cannot split by a project parameter, \
         which `quantities` with `by` does",
        schedule,
        Files::Write,
    ),
    edit("document_3d",ui_msg!("3D Document"),"{name?: string, view?: id, replace?: id, reference?: string, ids?: [id] or null for all elements, azimuth?, elevation?, target?: [x,y,z], width?, height?, scale?, lens?, section_box?, sheet?, sun?: {azimuth?, altitude?, shadows?, contours?, strength?}}. Capture a live vector projection with its own sun, optionally restricted to ids. Replace keeps the document's views, lighting, dimensions and drawings unless overridden.",document_3d),
    edit("selection_groups",ui_msg!("Grouping"),"{ids?: element ids, action?: group | ungroup | members}. Group independent elements, dissolve one nesting level, or expand the selection. With no parameters inspect the project hierarchy.",selection_groups),
    edit("renovation_filters", ui_msg!("Renovation Filters"), "{catalogue?: {name: phase filter}, renamed?: {old: new}, target?: view or viewport id or {3D}, set?: name | null}. With ids instead of target, restrict elements to one filter, or null for all. Drawings inherit on null. An empty string disables. Omit parameters to inspect the project filters.",renovation_filters),
    edit("graphic_overrides",ui_msg!("Graphic Overrides"),"{catalogue?: {rules, combinations}, target?: view or viewport id or {3D}, set?: key | null}. Ordered shared rules, first match per attribute. Zero disables, null inherits. Omit parameters to inspect the catalogue and assignments.",graphic_overrides),
    edit("model_options",ui_msg!("Model View Options"),"{catalogue?: {sets: {guid: {name, construction?, libraries?}}, plan?: guid, model?: guid}} reads or replaces the model view combinations. Use graphics to assign a combination to a saved view.",model_options),
    edit("pen_sets",ui_msg!("Pen set"),"{view?: id or {3D}, drawing?: id, layout?: true, set?: key, save_as?: name, rename?: name, remove?: true, number?: 1..255, entry?: {rgb?,mm?,description?}, ids?: [id], catalogue?: sets}. Named colours and print widths. Set 0 restores inheritance. Use number with ids to assign an element pen, 0 to clear.",pen_sets),
    edit("layers",ui_msg!("Layers"),"{view?: id or {3D}, combination?: key, catalogue?: {layers, combinations, stand_ins?: {standard layer 1..11 the project hasn't: the layer in its place}}, ids?: [id], layer?: key, display_order?: 1..14 | front | forward | backward | back | null, symbol?: {stories?, absolute_limit?: bool, display?: projected | projected_overhead | symbolic | overhead, or a shell's projected | outlines, pen?, fill_pen?, line_style?}} reads or changes project layers and saved view settings. Set symbol.stories to home or relevant for elements on a story. Use symbol.absolute_limit on walls, columns, beams, roofs, shells and morphs for the plan’s fixed lower limit. On walls symbol.fill_pen sets the cut hatch foreground, null inherits each material’s pen. Shared markers use the active plan as home. Layouts share one independent combination.",project_layers),
    edit(
        "graphics",
        ui_msg!("Visibility/Graphics"),
        "{view?: a level's, section's or elevation's name or id, or {3D} (the lowest level's plan unless given), hide?: [category, \
         …], show?: […], hide_elements?: [id, …], show_elements?: […], categories?: {category: override | null, …}, elements?: \
         {id: override | null, …}, filters?: [{filter, hidden?, projection?, cut?, halftone?, transparency?, scan?}, …], phase?: name \
         | null, phase_filter?: name | null, options?: {set: option | null, …}, layers?: {drawing: [layer, …] | null, …}, template?: name | null, \
         projection?: {cut_fill?, cut_pen?, outline_pen?, transparency?, hidden_edges?, hidden_pen?, hidden_style?}, \
         sun?: {shadows?, contours?, azimuth?: 0..360, altitude?: 0.1..90, strength?: 0..100}, \
         background_grid?: {visible?, main?: {enabled?, color?: [r,g,b], pen?: 0..16}, sub?: {enabled?, color?, pen?}, \
         spacing?: [X,Y] (mm), divisions?: [X,Y] (1..1000), rotation?: degrees (-360..360)} | null, \
         structure?: entire_model|without_finishes|core_only|load_bearing_core_only, \
         stories_3d?: {first: guid, last: guid, cut?: bool} | null (3D views and documents, whole intersecting elements unless cut, null shows all stories), \
         dimension_format?: {units: mm|cm|m|in|ft|ft-in, decimals?: integer, trim_zeros?: bool} | null (dimension lengths in this view and its sheets, \
         null follows the project, explicit units on a dimension type take precedence), \
         model_options?: guid | null, view_code?: text | null, view_name_from_source?: bool, orientation?: project_north|true_north (a plan's: which north is up; true north turns it on screen by the active \
         location's angle to true north, never the model), zoom?: [[x0,y0],[x1,y1]]|null (2D window in mm, center in model \
         coordinates and size along the displayed axes), rotation?: plan degrees counterclockwise (-360..360), zoom_fit?: bool \
         (fit visible contents), zoom_ignore?: bool (keep the current window when opening only), reset?: true} what a view hides and how it draws the rest; with \
         none of those, the view's settings as they are. A grid's element override may set `grid_extent`: [start, end] in mm \
         of elevation, for this section or projected elevation only. A category hidden (walls, floors, rooms, grids, dimensions, levels…, \
         in any case, singular or plural) leaves all its elements out of that view, and `hide_elements` the elements given. \
         In a 3D view rooms are hidden unless shown (`show: [rooms]`), every new 3D view so; shown, each is a \
         see-through solid. Subcategories are hidden and shown as categories are, and go with their category: under rooms, `roomreference` (the \
         reference cross, hidden by default), `roomname` and `roomarea` (hide both to keep just the number), `roomseparator` (room separation \
         lines); under doors and windows, `dooropening` and `windowopening` (a door's swing, a window's opening lines: the \
         object symbols that name the subcategory `Opening`); under walls, `framing` (a framed wall's studs, plates and \
         headers: hidden, its structure layer is drawn whole, as an unframed wall's) and `wallstructure`, `wallsubstrate`, \
         `wallthermal`, `wallmembrane`, `wallfinish` (a compound wall's layers of that function: hidden, plans, sections, \
         elevations and 3D draw the wall as its other layers); under floors, `floorframing` (a framed \
         floor's joists, rims and trimmers in 3D and sections: hidden, its structure layer is drawn whole) and \
         `floorframingline` (their outlines in a plan: shown unless the view hides them); under \
         roofs, `roofframing` (a framed roof's rafters, ridge boards, rims, trimmers, headers and \
         blocking in 3D and sections: hidden, its structure layer is drawn whole) and `roofframingline` (their outlines, \
         in a plan of the roof's level: shown unless the view hides them). An \
         override is {hidden?, projection?: style, cut?: style, halftone?, transparency?, scan?}, a style {color?, weight? (a pen, \
         0 to 16: 0 a hairline, the thinnest line the screen or printer draws at any scale; 1 to 16 widths on paper from 0.10 to \
         4 mm, 4 being 0.18 mm and 10 0.35 mm, a cut wall's outline), dash? (solid, dashed, dotted), fill?, foreground?, background?, no_fill?}, a colour [r, g, b] or \"#rrggbb\". \
         Foreground and background override independent pattern layers: {pattern: a fill pattern's name | null, color?: [r,g,b]}; \
         a null pattern hides that layer; a null foreground or background restores inheritance. They draw in plans, ceiling \
         plans, section cuts and filled regions, using drafting patterns at paper scale and model patterns at model size. \
         `no_fill: true` leaves model surfaces outline-only in plans and ceiling plans, independently for cut and projection; \
         false restores paint and null inherits. It does not affect sections or 3D. \
         Projection is what a plan sees below its cut plane, a section beyond its line and the annotation; cut is what the view \
         cuts; `fill` is the cut's poché, or a 3D view's surface; in a 3D view, and in what a section sees beyond its line, a \
         projection's `color` is the colour of the edges (weight and dash draw lines, and those are vectors). Halftone draws it \
         halfway to the paper; transparency (percent) sees through it in a 3D view. `scan` is what a point cloud's points are \
         coloured by: {by: normal | elevation | intensity, low?, high?}, `normal` their own colours, \
         `elevation` their height from blue through green to red between `low` and `high` (mm in the model; the scan's own foot \
         and head where not given), `intensity` through the same colours by each point's rank among the scan's intensities, \
         weakest blue and strongest red (a scan whose file had none keeps its colours); a projection `fill` still colours them \
         all one colour over it. Halftone and transparency only add: a \
         filter or an element can lighten what its category doesn't, not take its category's away. Overrides merge into the last (null takes a field or the override away); an element's own \
         beats the filters applied (the first prevailing), which beat the category's. `filters` replaces the list applied; \
         `template` follows a view template; `reset` takes away all of the view's own settings. `phase` is the phase the view \
         shows (the project's last unless it says) and `phase_filter` how it shows each status of what's in it (see `phase`); \
         `options` chooses the design option it shows of a set (the set's primary unless it says; see `option`); `layers` the \
         layers of each CAD drawing it hides, by the drawing's name (null shows them all again)",
        view_graphics,
    ),
    edit(
        "section_box",
        ui_msg!("Section Box"),
        "{view?: a 3D view's name or id ({3D} unless given), on?: true | false (true unless given), min?: [x, y, z], max?: \
         [x, y, z]} the box a 3D view is cut to: six planes square to the axes, keeping what lies \
         between `min` and `max` (mm; each at least 10 mm past the other on every axis), the model's surfaces and its point \
         clouds alike, so a scan's floors and ceilings can be cut away to show its walls. What it cuts away isn't drawn or \
         picked. A corner not given stays where it was; turned on with none, it's fitted round the model, 300 mm clear of \
         it. `on: false` turns it off and keeps its extents for when it's turned on again",
        section_box,
    ),
    edit(
        "orient_to_view",
        ui_msg!("Orient to View"),
        "{view?: a 3D view's name or id ({3D} unless given), to: a view's name or id, ceiling?: true | false, box?: true | false \
         (true unless given)} turns a 3D view to look as view `to` does: a floor \
         plan from above and a ceiling plan (a level's with `ceiling: true`) from below, a degree short of straight and facing \
         north; a section or an elevation square to its line, level; another 3D view from where it looks. With `box`, it also \
         cuts the view to what `to` shows with its section box (see `section_box`): a plan's crop (the model's extent without \
         one) from the bottom of its view range to its cut plane, a ceiling plan's from its cut plane to its top; a section's \
         or an elevation's line from its near clip to its far clip (as far as the model reaches without one), as high as its \
         crop. A section box is square to the axes, so a section at an angle, or another 3D view, leaves the box as it was. \
         Returns the camera's `azimuth` and `elevation` (degrees, as `render` takes them) and the `section_box` set, or null",
        orient_to_view,
    ),
    edit(
        "perspective",
        ui_msg!("Perspective"),
        "{view?: a 3D view's name or id ({3D} unless given), on?: true | false (true unless given), lens?: mm} a 3D view seen \
         in perspective, as through a camera, or with `on: false` parallel (axonometric) again, as the ViewCube's Toggle to \
         Perspective and Toggle to Parallel do. `lens` is the focal length it is seen through, 10 to 600 mm on a 35 mm camera \
         (whose 36 mm of film is the picture's width): 35 unless given or set before; turned off, it keeps it. The eye stands \
         back from the middle of the picture as far as the lens and the zoom say; `render` takes how high it stands. Switching \
         projection preserves category visibility, including the default 3D view's level lines.",
        perspective,
    ),
    edit(
        "graphic_display_options",
        ui_msg!("Graphic Display Options"),
        "{view?: a 3D view's name or id ({3D} unless given), edges?: true | false, silhouette?: px, ambient_shadows?: true | \
         false, eye_dome?: true | false, daylight?: {sun_color?: [r,g,b], ambient_color?: [r,g,b], sun_intensity?, \
         ambient_intensity?, sun_to_ambient?} | null, \
         sun?: {shadows?, contours?, azimuth?: 0..360, altitude?: 0.1..90, strength?: 0..100}} how a 3D view draws its edges and shadows: `edges`, the lines where its \
         surfaces meet in Shaded (on unless turned off; Hidden Line always draws them); `silhouette`, an outline that many \
         pixels wide (a whole number, 0 to 10; 0, the default, for none) round what stands in front of what is further off \
         or of nothing; `ambient_shadows`, soft shadows where faces meet inside a corner (off unless turned on); `eye_dome`, \
         eye-dome lighting, a point cloud's points darkened where they lie behind their neighbours, so its edges read (on \
         unless turned off). Daylight applies to all project cameras. Its colors use RGB bytes and its intensities and the \
         contribution of sunlight to ambient light use whole percentages from 0 to 100. Null restores the standard lighting. \
         Sun angles and shadows remain local to the view. What is left \
         out stays as it was; with none of them it only says what the view has",
        graphic_display_options,
    ),
    edit_files(
        "background",
        ui_msg!("Background"),
        "{view?: a 3D view's name or id ({3D} unless given), kind?: none | solid | two_color | gradient | image, color?, top?, \
         bottom?, stops?: [[percent, colour], …], path? | picture?, fit?: fill | fit | stretch, ground?: colour | false} what a \
         3D view shows where the model doesn't. Colours are \"#rrggbb\" or \
         [r, g, b]. `kind` fills it: `none`, the canvas's paper; `solid`, one `color`; `two_color`, `top` over the picture's \
         middle and `bottom` under it; `gradient`, blended down the view through `stops`, each a colour at a percent from 0 \
         (the top) to 100 (the bottom), 1 to 16 of them in any order; `image`, a PNG, JPEG or WebP file (`path`, taken into the \
         project as `image` takes one) or a picture the project holds (`picture`, its id from `assets`), filling the view \
         (`fill`, cut to its shape, the default), whole within it (`fit`) or stretched over it (`stretch`). `ground` turns the \
         horizon on: everything the view shows at elevation 0 and below is that colour, its edge following the camera as it \
         turns (in perspective the eye's level, far off; in a parallel view as if seen through the default lens, so from \
         the top the ground fills it); `false` turns it off. What is left out stays as it was, a colour not had yet a sky's or a ground's. With \
         neither `kind` nor `ground` it only says what the view has. Returns {view, background}",
        background,
        Files::Read,
    ),
    edit(
        "camera",
        ui_msg!("Camera"),
        "{eye?: [x, y, z], target?: [x, y, z], lens?: mm, view?: a 3D view's name or id, name?, sun?: {azimuth?, altitude?, shadows?, contours?, strength?}} a 3D camera with independent lighting copied from the 3D window. \
         With `eye` (where the camera stands, mm) and `target` (what it looks at, mm) it makes a new \
         named perspective 3D view looking from `eye` at `target` through `lens` (35 mm unless given, 10 to 600), named \
         `name` or by number (\"Camera 1\", \"Camera 2\"…). Level lines inherit visibility from the default 3D view, or start \
         hidden when it does not exist. Change them using `graphics` with `show: [levels]` or `hide: [levels]`. \
         With `view` too, it gives that 3D view the camera instead (its \
         id stays; `{3D}` may be given one): a point left out stays as that camera has it, so `lens` alone or one point \
         alone changes just that, and a view without a camera yet needs both. With `view` and none of `eye`, `target` or \
         `lens` it reads the camera back: `eye`, `target`, `lens` and whether the view is in perspective (null eye/target \
         for a view with no camera yet). The eye is never on the target, so the view always has a direction to look in",
        camera,
    ),
    edit(
        "work_plane",
        ui_msg!("Work Plane"),
        "{view?: a 3D view's name or id ({3D} unless given), level?: a level's name or id, points?: [[x, y, z], [x, y, z], \
         [x, y, z]], surface?: {point: [x, y, z], normal: [x, y, z]}, offset?: mm} what a 3D view sketches on: \
         a level; the plane through three `points` (not along a line), facing up unless upright; or a \
         surface of the model, a point of it and the way it faces (a wall's face, picked). Any of them may be moved `offset` mm \
         along its normal (up, for a level; 0 unless given), and may lie at any angle, upright too: what a tool may sketch on \
         it is up to the tool (a floor, a ceiling, a roof and a shaft need a level plane, and stand on the highest level at or \
         below it). Given only `offset`, the plane as it is is moved by that instead. Given nothing, it's the lowest level \
         again, as it is until set. A level deleted takes its work plane with it. As the Work Plane dialog's Name: `name` \
         (`Level : Level 2`, `Reference Plane : Ramp`, or a level's or a named reference plane's own name), or `ref_plane` (a \
         reference plane of the project by name, id or GUID): on a reference plane the work plane follows it, moved and turned \
         with it; `dissociate: true` leaves it where the plane is now and no longer following (as does deleting the plane). \
         Says the plane: its `name` as the dialog's Current Work Plane says it, its `level` or `ref_plane` (ids), a point of \
         it (`origin`), its `normal`, its height at the origin where it isn't upright (`z`) and its `slope` in degrees from level",
        work_plane,
    ),
    edit(
        "filter",
        ui_msg!("View Filter"),
        "{name, categories?: [category, …], rules?: [{field, op, value}, …], delete?: true} a view filter, \
         the elements of its categories (any a schedule can be of: walls, doors, rooms, components…) that hold \
         every rule, a schedule filter's (`field` of the category, `op`: equals, not-equals, greater, greater-or-equal, less, \
         less-or-equal, contains, not-contains, begins-with, not-begins-with, ends-with, not-ends-with, has-value, \
         has-no-value; `value`), and every element of them without rules. A view applies it with `graphics {filters}`, \
         hiding what it picks out or drawing it another way. Gone, views stop applying it. Replies with the filter and the ids \
         it picks out; `name` alone reads one",
        view_filter,
    ),
    edit(
        "template",
        ui_msg!("View Template"),
        "{name, from?: a level's, section's, elevation's or 3D view's name or id, like?: another template's name, \
         kind?: plan | section | 3d | null, rename?, controls?: [categories, filters, range, \
         phase, options, scale, detail, style, background_grid, stairs], stairs?: {below?, same?, above?} | null, view_range?: {top?, cut?, bottom?, depth?, absolute_limit?, top_from?, bottom_from?, depth_from?}, phase?, phase_filter?, options?, \
         scale?: 1 | … | 100000, detail?: coarse | medium | fine, visual_style?: shaded | hidden_line | wireframe, \
         background_grid?: grid settings as in graphics, hide?, show?, categories?, filters?, reset?, delete?: true} a view template: settings under a name for \
         views to follow with `graphics {template}`. `kind` is the views it is for (plans, elevations and sections, or 3D \
         views; null, any), which `from` sets; `like` makes a new one a copy of another (Duplicate); `rename` names it anew, \
         and its views follow it under that name. `from` takes a view's categories (hidden and overridden), filters and, a \
         plan's, view range and stair display, its phase and phase filter, its design options, its scale, detail level and visual style; \
         `controls` is what views following it get from it (all ten unless it says) and cannot change for themselves: its \
         categories, its filters, a plan's view range, its phase with its phase filter, its design options, its scale (`scale` \
         command), its detail level (`detail`), its visual style (`visual_style`), a plan's stair display (`stair_display`). `stairs` merges \
         into how its plans show stairs as `stair_display` takes them (null: as each type says). `hide`, `show`, `categories`, `filters`, \
         `phase`, `phase_filter`, `options`, `scale`, `detail`, `visual_style`, `background_grid` and `reset` change it as they change a view; \
         `view_range` merges into its range, its planes measured from the level of each plan that follows it (associated, \
         above, below, {stories: n}, project_zero or unlimited; never a level named, as `modify` may give a plan's). Changed, every view following it follows. Gone, they keep their own settings. \
         `name` alone reads one",
        view_template,
    ),
    edit(
        "phase",
        ui_msg!("Phasing"),
        "{name?, before?, after?, rename?, delete?, into?, now?, overrides?} the project's phases, in order. \
         A project starts with Existing and New Construction. `name` alone adds a phase at the end (or `before` \
         or `after` another); with `rename`, renames it (its elements, views and templates follow); with `delete`, takes it \
         out, its elements made and taken down in `into` instead (needed while anything holds it). An element is made in a \
         phase (its `Phase Created` parameter, the first unless it says) and may be taken down in a later one (`Phase \
         Demolished`), set with `modify {params}`; `now` (a phase, or null) is the phase what this session's commands make \
         is made in (the first phase leaves no value), and nothing they make comes down (see `renovation`). A view shows a phase and a phase filter (`graphics {phase, \
         phase_filter}`): what's made after it isn't there, what's taken down before it neither, and the rest is new (made in \
         it), existing, demolished (taken down in it) or temporary (both), each shown as its phase filter says (see \
         `phase_filter`). `overrides` ({new|existing|demolished|temporary: override | null}, merged: an override as \
         `graphics` has it, without hidden) is how a phase filter draws what it says overridden; the first two statuses \
         start halftone and dashed red. Replies with the phases, `now` and the overrides",
        view_phases,
    )
    .menu("Manage > Phasing"),
    edit(
        "renovation",
        ui_msg!("Renovation"),
        "{status?, ids?, phase?} the status of the work, as a renovation palette sets it, over the project's phases: `phase` \
         is the work's (the project's last unless it says; a view's), the one before it what stands. `status` (existing, \
         demolished or new) alone is what this session's commands make from now on: existing is made in the phase before, \
         demolished made there and taken down in `phase`, new made in `phase`; null follows the view again (no phase of the \
         session's own, as `phase {now: null}`). With `ids` it gives those elements that status instead, in one undo step, a \
         door or window a phase of its own; existing and demolished keep an earlier phase an element was made in. `ids` alone \
         reads them. Refused in a project of one phase. Replies with the session's `status` in `phase` (null when it follows \
         the view), `now` and `demolish` (its phases), `existing_phase` and `new_phase`, and with `ids` each one's `status` \
         (new, existing, demolished, temporary, or null where it isn't in `phase`) in `elements`, and `selection`: theirs \
         when they share it, else mixed",
        renovation,
    )
    .menu("Manage > Phasing"),
    edit(
        "phase_filter",
        ui_msg!("Phase Filter"),
        "{name, new?, existing?, demolished?, temporary?, delete?} a phase filter: how a view shows each status of what's in \
         its phase, each `by-category` (as its category and the view's overrides say), `overridden` (as the project's \
         overrides for that status say) or `not-displayed`. A project has Show All, Show Complete, Show New, Show Previous + \
         Demolished and Show Previous + New; any may change. A new one starts by category throughout. One in use by a view or a \
         template can't be deleted. Replies with the filter",
        view_phase_filter,
    )
    .menu("Manage > Phasing"),
    edit(
        "option",
        ui_msg!("Design Options"),
        "{set?, options?, primary?, option?, rename?, delete?, accept?, now?} sets of design options. \
         `set` with `options` ([names]; no colons) makes a set or changes its options (one with elements in \
         it stays), `primary` is the option a view shows unless it chooses (the first by default). An element is in an option \
         by its `Design Option` parameter, `set: option`, set with `modify {params}` (a door or window with none is in its wall's); \
         it shows only in a view that shows that option: `graphics {options: {set: option | null}}`. `now` (`set: option`, or \
         null) is the option what this session's commands make is made in. `rename` renames the set, or with `option`, one of \
         its options (elements and views follow). `accept` keeps the primary option's elements in the model and deletes the \
         others' (and the set); `delete` deletes the set and every element in its options. Replies with the set (`deleted` \
         lists the elements that went)",
        design_options,
    )
    .menu("Manage > Design Options"),
    Command {
        id: "measure",
        label: ui_msg!("Measure"),
        params: "{from: [x, y], to: [x, y]} what a ruler laid between two points reads (mm): its `length`, its parts `dx` and `dy`, \
                 and its `angle` in degrees from east, counter-clockwise; it changes nothing",
        run: measure,
        undoable: false,
        menu: None,
        files: Files::None,
    },
    edit(
        "circuit",
        ui_msg!("Circuit"),
        concat!(
            "Two commands in one id. (1) A circuit of the model: {devices: [ids], panel: id, name?, number?, rating?, poles?, voltage?, \
             classification?, demand_factor?, wires?} makes one: the devices (components of an object with a power connector, each in one \
             circuit) on a distribution board, behind a breaker of `rating` amperes (a standard one for the load unless given) and `poles` \
             (the devices'), at the `voltage` its board's system supplies (a voltage of the project; unset, the system's line-to-neutral \
             for one pole, line-to-line for more), `number` on the board (the next free unless given), `classification` (its devices'), \
             `demand_factor` (above 0 up to 1, 1) and `wires` {hot: {wire_type, section}, neutral?, ground?} (sections of the wire type's \
             table, in mm²). {id, ...} changes one, merging fields; {id, add?: [ids], remove?: [ids]} its devices; {id, delete: true} \
             takes it away; {list: true} or {panel: id} lists the circuits, all or a board's, each with its devices, installed and \
             demand VA, current and the load of each pole. A device draws at its connector's voltage, within the band of the circuit's \
             voltage, on as many poles as the circuit has, and a refusal names both voltages. Circuits are not copied. A device of a symbol \
             set (an instance `Circuit` and `Show Circuit`) is labelled by its circuits, after this and any command that changes one \
             (`modify`, `delete` of it or its board): `Circuit` is their names (else numbers) by number, cleared when it leaves every \
             circuit; `Show Circuit` turns on only where the device holds no value of it; `Circuit 2` and a group's members are \
             not written. (2) The sizing: ",
            "{load, apparent?, demand?, power_factor?, phases?: FN|FF|3F|3FN, system?: 127/220|220/380|230/400, use?: lighting|power, length?, \
         method?, insulation?: pvc|epr, conductor?: flexible|rigid, ambient?, grouped?, bundle?, spacing?, soil?, section?, breaker?, \
         drop_limit?, reduced_neutral?} one electrical circuit sized as NBR 5410:2004 asks, for copper: `load` in W (or VA with \
         `apparent`), `demand` (0 to 1, 1) and `power_factor` (over 0 to 1, 1; a first value, not a claim about the load), `phases` \
         (FN one phase and neutral, the default; FF; 3F; 3FN balanced), the voltage `system` (127/220), `use` (power: 2.5 mm² at least; \
         lighting 1.5), `length` to the farthest load (mm; none: no drop is checked), the installation `method` of Tabela 33 (7: a \
         conduit in masonry; also 1 to 8, 11, 11A, 61, 61A), `insulation` (pvc 70 °C, or epr 90 °C), `conductor` (flexible, the larger \
         resistance; or rigid), `ambient` °C (30 in air, 20 in soil), `grouped` circuits in the conduit (this one included), `bundle` \
         (method 11 cables bundled), `spacing` between buried conduits (mm) and `soil` resistivity (K·m/W), and a `section` (mm²) and \
         `breaker` (A) already chosen, which are never made smaller. Replies with the design current, the section and breaker that give \
         I_B ≤ I_n ≤ I_Z (which gives I_2 = 1.45 I_n ≤ 1.45 I_Z for the breakers of NBR NM 60898) with the drop within `drop_limit` (4 %), the current the section carries, the drop, \
         the conductors (phases, neutral, protective), the factors, and what the chosen section and breaker give. It changes nothing; \
         aluminium, trays, several layers, short circuit and harmonics are not checked",
        ),
        circuit,
    ),
    other(
        "conduit_fill",
        ui_msg!("Conduit Fill"),
        "{section, phases?: FN|FF|3F|3FN, circuits?, reduced_neutral?, family?, size?} the fill of a conduit as NBR 5410 asks, for the \
         conductors of a circuit (its phases, neutral and protective conductor, of `section` mm²) times `circuits` in the same conduit \
         (1): their cross-sections by outside diameter over the conduit's inside, at most 53 % for one cable, 31 % for two, 40 % for \
         three or more. `family` (pvc-thread, pvc-solder, steel-heavy, steel-rir; pvc-thread) and `size` (its mark, e.g. 3/4\"; none: \
         the smallest that fits). The dimensions are the makers' own from their catalogues, each object naming maker, document, page \
         and address; the inside diameter is the outside less twice the wall. The data covers the flexible 750 V PVC cable of 0.5 to \
         240 mm² only: there is no `insulation` key, and a section above 240 mm² is `pending`, never guessed. `sections_mm2` lists the \
         conductors of one circuit (`circuits` of them are in the conduit). Cable trays are not sized. \
         It changes nothing",
        conduit_fill,
    ),
    other(
        "drain_size",
        ui_msg!("Size a Sanitary Drain"),
        "{units?, fixtures?: {wc?, lav?, sink?, shower?, laundry?}, role?: branch|main|stack, slope?, floors?, min_dn?} the DN of a \
         sanitary drain as NBR 8160 asks, by the fixture units (UHC) it carries: `units`, or `fixtures` counted (Tabela 3: a water \
         closet 6 UHC and DN 100, a lavatory 1 and 40, a sink 3 and 50, a shower 2 and 40, a laundry tub 3 and 40; the drain is never \
         smaller than the fixtures' own). `role`: a `branch` (ramal de esgoto, Tabela 5, the default), a `main` (subcoletor or coletor \
         predial, Tabela 7 by `slope`, a fraction, 0.01 by default; DN 100 at least) or a `stack` (tubo de queda, Tabela 6 by the \
         building's `floors`, up to three or more). `min_dn` is the largest drain flowing into it. Replies with the `dn`, what it \
         carries (`capacity`) and the `minimum_dn` the fixtures ask. A blank in the standard's table means not allowed: DN 100 and 150 \
         carry nothing in a building drain at 0.5 %, and a branch or a building drain never borrows the other's table. For a `main` \
         every fixture given counts, where item 5.1.4.2 counts only the largest fixture of each bathroom in a residential building: pass `units` already \
         reduced to follow it. It changes nothing",
        drain_size,
    ),
    other(
        "vent_size",
        ui_msg!("Size a Sanitary Vent"),
        "{units, wc?, stack_dn?, length?, trap_dn?} the DN of a sanitary vent as NBR 8160 asks, by the units (UHC) of what it vents: a \
         branch vent (ramal de ventilação, Tabela 8; `wc` says a water closet is in the group), or, with `stack_dn` (the DN of the \
         stack or drain served) and `length` (mm, from its foot to its open end), a vent stack or header (Tabela 2). `trap_dn` adds the \
         longest run from a trap of that DN to its vent (Tabela 1). It changes nothing",
        vent_size,
    ),
    other(
        "hydrant_size",
        ui_msg!("Size Hydrants"),
        "{column?: 1-5, area?, type?: 1|2|3|4-40|4-65|5, hydrants?, inside?, nominal?, material?: steel|steel-wet|copper|pvc|pex, length?, rise?} \
         hydrants and hose reels as IT 22/2025 of the CBPMESP asks. With `column` (of Tabela 3, by the occupation) and `area` (m², \
         built) it replies the system type and the fire reserve (m³). With `type` (Tabela 2; 4 comes as 4-40 or 4-65 by its nozzle) \
         it replies the design flow, that of the two most unfavourable jets (`hydrants`, 2 by default), and the head at the nozzle; \
         with `inside` (mm) it also replies the speed (5 m/s at most), the Hazen-Williams head loss over `length` (m) of the \
         `material` (Tabela 1: `steel` is black steel in a dry system, C 100, the lowest steel row and the default, `steel-wet` is galvanised or wet, C 120), the head needed at the start of the pipe with its `rise` (mm, up) and, with `nominal` (mm), whether \
         the pipe is big enough (DN 65; DN 50 for types 1 and 2). `length` and `rise` are in millimetres. `need_mca` is the nozzle \
         head + the head loss of the straight pipe + the rise: it leaves out the hose, the fittings and the pressure at the source \
         (`need_covers` says so), and `ok` is only the nozzle head within 100 mca, the speed and the pipe's size (`ok_covers`), not \
         a verdict on the design. A `type` that contradicts `column` and `area` is an error. Notes 1 and 2 of Tabela 3 (a system one type lower in some cases) are not applied. `region` is SP, the only one: this is the \
         São Paulo rule, and no other state's. It changes nothing",
        hydrant_size,
    ),
    other(
        "network",
        ui_msg!("Pipe Network"),
        "{system?, level?, tolerance?} the pipe network, worked out from the model and never stored: where pipes' ends and the \
         pipe connectors of fixtures, fittings and valves meet. Points within `tolerance` mm (1 by default, 50 at most) are one node; a \
         pipe's end or a connector on another pipe's length is a node too, splitting that pipe into two edges (the element stays \
         whole); a fitting's or a valve's connectors are joined through it, a fixture's are not (its waste and its water are \
         networks of their own). `system` keeps the networks that pipe system's pipes are in; `level` (a name, id or GUID) only \
         that level's pipes and components. It replies `nodes` (`at`, what meets there: a pipe's `start` or `end`, a pipe `along` \
         which it lies, a component's `connector` and its `domain`), `edges` (a pipe's piece and its `length`, or `through` a \
         fitting), `groups` (the elements joined together, their pipes' systems and their connectors' domains), `open` (ends and \
         connectors that meet nothing) and `warnings`, which never refuse the model: \
         `systems_meet` (pipes of two systems in one network), `domains_meet` (connectors of two domains, waste and cold water), \
         `joined_mid_run` (a pipe met along its length, with no fitting) and `smaller_downstream` (in a network with a waste \
         connector, a pipe leaving a node downhill narrower than one coming down to it). \
         It changes nothing",
        network,
    ),
    other(
        "load_points",
        ui_msg!("Residential Load Points"),
        "{rooms?: [{name, area, perimeter, kind?: bath|kitchen|service|dry|veranda|other, points?}], alternative?, standard?} the lighting \
         and the general-use outlets (TUG) of a dwelling's rooms as NBR 5410:2004 item 9.5.2 asks. The numbers are the \
         project's electrical code's `load_points` section (Manage > Building Codes, NBR 5410 in OpenArchiStudio's codes; every row naming \
         its source), as the project or an amendment changed them; `standard` names a set of OpenArchiStudio's instead, and the answer gives `standard`, `standard_source`, `lighting_source` and \
         each room's `source`. The rooms are `rooms` (`area` in m², \
         `perimeter` in millimetres, `points` the outlets the room has, the least it needs when absent) or, without it, the rooms of the \
         model, measured inside the walls' finish, with the power outlets and the luminaires that stand in each (the room a \
         component's point is in, at the walls' centre lines; standing in the last phase, primary design options): `tug_points` and \
         `lighting_points` are those drawn, and a room with no luminaire is not `ok`. Where the model draws no outlet, or no \
         luminaire, at all, that count is the least instead (`counted` says which were drawn). A room's kind is known by its name (Portuguese or English: banheiro, cozinha, copa, \
         área de serviço, lavanderia, sala, dormitório, varanda…) unless `kind` gives it; a name that says none is `other`. Lighting: 1 \
         ceiling point of 100 VA up to 6 m² and 60 VA more for each whole 4 m² above. Outlets: a bathroom 1; kitchen, pantry, service \
         area, laundry one for each 3.5 m of perimeter; room, bedroom one for each 5 m; veranda 1; the others 1 up to 6 m² and one \
         for each 5 m above. Power: in a bathroom, kitchen, pantry, service area or laundry 600 VA for each of the first 3 points and \
         100 VA for the others; elsewhere 100 VA a point; on the points a room has. Where those rooms have more than 6 points \
         together `alternative: true` takes 600 VA for the first 2 of each (`alternative_possible` says when). A kitchen or pantry \
         also needs 2 outlets over the sink's counter (`counter_outlets`). Not applied: the exceptions to the lighting point and to \
         a veranda's outlet, the placement of the outlets and the TUE (`not_covered`). \
         It changes nothing",
        load_points,
    ),
    other(
        "dr_check",
        ui_msg!("Check Residual-Current Protection"),
        "{circuits: [{name, points: [{place, kind, rating?, height?, outdoor?}], residual?, it_continuity?}], building?: residential|other, standard?} \
         which circuits NBR 5410:2004 asks additional protection by a high-sensitivity residual-current device (DR, 30 mA at most) \
         for. The rules are the project's electrical code's `rcd` section (NBR 5410 in OpenArchiStudio's codes, every rule naming its \
         source), as the project or an amendment changed them; `standard` names a set of OpenArchiStudio's instead, and the answer gives `standard`, `standard_source` and, \
         for each circuit, the `sources` of its `reasons`. A circuit's `points` are what it serves: `place` is bath (a place with a bathtub or a shower), external, kitchen (or \
         pantry-kitchen), laundry, service (service area), garage, wet (another wet internal area) or dry; `kind` is outlet, lighting or \
         fixed (another point of use); `rating` an outlet's rated current in A (32 A at most is covered; unknown, it is taken as covered), \
         `height` a light's in mm (in a dwelling a light 2500 mm up or more in the wet rooms is left out), `outdoor` an internal outlet \
         that may feed equipment outdoors. It is needed where any point is in a bath place, an outlet is in an external area or may \
         feed equipment outdoors, and, in a dwelling (the default `building`), any point is in a kitchen, laundry, service area, garage \
         or wet internal area (outside a dwelling, only their outlets). `it_continuity` marks an IT circuit that must not be cut, for \
         the safety of persons or to keep lives, which is left out (`exempt`). `residual` is the rated residual current of the device \
         the circuit has, in mA: `ok` is whether it is 30 or less, and `missing` names the circuits that need one and have none. \
         Not covered: the further rules for the volumes of a bathroom and for swimming pools (`not_covered`). \
         It changes nothing",
        dr_check,
    ),
    other(
        "bath_volumes",
        ui_msg!("Check Bathroom Volumes"),
        "{fixture: {outline?: [[x, y], …], shower?: [x, y], floor?, rim?}, things: [{name?, kind, at: [x, y, z], ip?, class?, supply?, voltage?, rcd?, serving?}], public?, standard?} \
         which of the volumes around a bathtub or a shower each thing stands in, and whether it may stand there, as NBR 5410:2004 \
         item 9.1 asks. The numbers are the project's electrical code's `bath_volumes` section (NBR 5410 in OpenArchiStudio's codes, every \
         volume and every thing it allows naming its source), as the project or an amendment changed them; `standard` names a set of \
         OpenArchiStudio's instead. `fixture` is the \
         tub, tray or recess in plan (`outline`, mm) or the outlet of a shower with no tray (`shower`), `floor` the level one stands on \
         (mm, 0 by default) and `rim` the tub's rim above it (mm, 0 by default). Volume 0 is the inside up to the rim (none for a shower \
         with no tray); 1 over it up to 2.25 m (0.6 m round a shower with no tray); 2 out 0.60 m more, up to 3 m, so over volume 1 \
         too; 3 out 2.40 m more, up to 2.25 m. A thing's `kind` is outlet, switch (any device that protects, isolates or controls), \
         box (a junction box; `serving` when it connects only equipment of these volumes), luminaire, heater (a water heater) or \
         equipment; `ip` the second digit of its IP code, `class` I, II or III, `supply` mains (the default), selv (with `voltage`, V) \
         or separation (its own separating transformer), `rcd` the residual-current device that protects it, mA. Each comes back \
         with its `volume` (null outside them all), the least `ip_min` there (IPX7, 4, 3 and 1; IPX5 in volumes 2 and 3 of a \
         `public` bathroom), `allowed`, `ok` (allowed, with an IP known and enough), `why` and `sources`; `failing` names the \
         things that are not `ok`. In volume 0 only SELV up to 12 V; no outlet or switch in volumes 0 to 2 (a switch at SELV \
         excepted); a heater of class I or II in volume 1 and 2, a luminaire of class II in volume 2; an outlet in volume 3 by \
         separation, SELV or a residual-current device of 30 mA at most. The volumes are measured straight: the walls and \
         partitions they go around are not seen (`not_covered`), so what stands behind one is taken as inside. \
         It changes nothing",
        bath_volumes,
    ),
    other(
        "dps_check",
        ui_msg!("Check Surge Protection"),
        "{region: AQ1|AQ2|AQ3, overhead?, accepted_risk?, risk_to_people?, purpose?: line|direct|both, earthing?: TT|TN-S|TN-C|IT, \
         uo?, before_dr?, system?: 120/208|127/220|220/380|230/400|277/480|400/690, neutral?, phases?: 1|3, existing?, signal_lines?: [telephone|data|video|tv|antenna|interconnection]} surge protection (DPS) of \
         a power line as NBR 5410:2004 asks. It is required where the line is `overhead` (wholly or partly, or the installation has an \
         overhead line itself) and the `region` is AQ2 (more than 25 days of thunderstorms a year), or in any AQ3 region (5.4.2.1.1); \
         `accepted_risk` is the project taking a calculated risk the standard allows, never where the omission may put people at risk \
         (`risk_to_people`), and `exempt` says it was taken. When it is required the reply gives where it stands by its `purpose` \
         (line, the default: surges the line carries and switching surges, at the entry or the main board; direct: lightning on the \
         building, at the entry; both; `existing` adds the meter box of an existing individual unit), with `earthing` (and whether the \
         line has a `neutral`, yes by default) the connection scheme or schemes of Figure 13, with `phases` (3 by default) the least \
         nominal discharge current (5 kA for each mode; 20 kA three-phase or 10 kA single-phase between the neutral and the PE of \
         scheme 3) and impulse current (12.5 kA; 50 or 25 kA there), and the connecting conductors (4 mm² copper at least, 16 mm² \
         against direct lightning, 0.5 m in all). With `earthing`, `uc_min` is the least continuous operating voltage Uc of Tabela 49 for \
         each pair of points the device connects (1.1 Uo; Uo between the neutral and the PE; √3 Uo phase to PE in IT; U in IT without a \
         neutral), in volts when `uo`, the phase-to-neutral voltage, is given. `signal_lines` are the external signal lines, each protected at the entry. Not \
         covered: the overcurrent device of the DPS (6.3.5.2.5) and coordination (`not_covered`). `before_dr` is for a DPS upstream of \
         a DR, which in TT takes scheme 3 only (6.3.5.2.6 b); with `earthing` the reply also gives the follow current between neutral \
         and PE and the short-circuit the DPS must withstand (6.3.5.2.4 e). It changes nothing",
        dps_check,
    ),
    other(
        "demand",
        ui_msg!("Demand and Service Category"),
        "{utility?: CPFL|ENEL|CELESC, building?: residential|other, system?: 127/220|220/380, area?, outlets?, lighting_points?, \
         lighting_outlets?: {use, kw, pf?}, heaters?, boilers?, appliances?, stoves?: [{w, count?}], air_conditioners?: [{btu | va and w, \
         count?}], air_use?: residential|commercial, motors?: [{cv, phases: 1|3 | kva and kw, count?}], special?: [{kind: arc_weld|\
         resistance_weld|xray, kw, count?}], hydromassage?: [{w, count?}]} the demand D (kVA) of an installation and the category of \
         service it asks of the `utility`, by that utility's own standard, since NBR 5410 gives no demand factors. `utility` is \
         the one the project is held to in Manage > Building Codes when not given, else required: CPFL (GED 13 version 46.0, 19/03/2026: CPFL Paulista, Piratininga, Santa Cruz and RGE) or ENEL (GRI-0017 version 02, \
         06/03/2025) or CELESC (N-321.0001, revision of December 2025), or one whose categories are a building code's (the `entrance` section of its amendment over NBR 5410, as the project \
         changed it where the project holds it): \
         FECOERGS (the RIC BT REGD 035.01.06 of Rio Grande do Sul's cooperatives; a member such as COPREL or CERTEL by its own name, \
         with its own changes), HIDROPAN (RIC 2014), ENERGISA (NDU 001 version 7.0; a company such as EMT by its own name), \
         EQUATORIAL (NT.00001 revision 09) or COPEL (NTC 901100); any other is refused until its tables are added. A utility of the data takes \
         `{utility, system?, entrance?: individual|metering_centre, installed_kw?, demand_kva?, phases?: 1|2|3}`: `system` and \
         `entrance` name its table (the first of the file by default; a table the standard gives only some `members`, as Energisa's \
         Tabela 16, is refused to the others), and the category is the first row whose installed load and \
         demand hold the unit, with its breaker (two values where either will do), measurement and the other `columns` as printed, \
         each explained; `candidates` names every row that holds it, and a row that goes by what was not given is named in \
         `category_note`; `changed_by` cites a member's own document. CELESC, too, leaves the demand to the designer: `{utility: CELESC, network?: 220/380|220/440, installed_kw, phases?: \
         1|2|3, demand_kva?}` gives the category of Tabela 01 by the installed load (A single-phase 220 V, M single-phase \
         220/440 V, B two-phase, C three-phase), its breaker, phases and wires, the connection and entry branches and the \
         earthing conductor; `phases` picks the supply an appliance asks for whatever the load. ENEL does not work out a \
         demand, for its specification leaves it \
         to the designer (Anexo A, note 11): `{utility: ENEL, network: aerial|aerial_120_240|underground|underground_submersible, installed_kw, \
         phases?: 1|2|3, demand_kva?}` frames the supply by the installed load in kW: Anexo A (aerial, 127/220 V), C (aerial, 120/240 V), \
         D (underground, surface, 127/220 V) or E (underground, submersible): the category (E with its junction box), the breaker, the connection and entry branches, the earthing conductor and the measurement; where two \
         categories hold the load (B1 and C1 of A, from 10 to 11 kW) `candidates` names both and `phases` picks one. `network: aerial_delta` (Anexo B, 120/240 V \
         delta with a neutral) goes by `demand_current_a`, the designer's demand current in A, and gives the smallest breaker that holds it. \
         `demand_kva` is carried as the designer gives it. For CPFL: `D = a + b + c + d + e + f + g + h + i`: a lighting and outlets (in a dwelling, `area` m² \
         gives the least outlets of Tabela 2, or `outlets` above 250 m² (100 W each, and the kitchen's 3 of 600 W), and `lighting_points` of \
         100 W; in another building `lighting_outlets` declares its `use` (auditorium, shop, barbershop, club, school, office, garage, hospital, \
         hotel, church, industry, restaurant), kW and power factor, by Tabela 15), b `heaters` (showers, taps, instant heaters, irons: Tabela 4 \
         by their number in all), c `boilers` (Tabela 5), d `appliances` (dryers, ovens, dishwashers, microwaves: Tabela 6), e `stoves` \
         (Tabela 7), f `air_conditioners` (a `btu` of Tabela 8, or `va` and `w`; a factor of 1, or Tabela 9 for `air_use` commercial), g \
         `motors` (a `cv` of Tabela 13 or 14 with its `phases`, or `kva` and `kw`; Tabela 10 by rank, the biggest first), h `special` \
         equipment (Tabela 11, power factor 0.75), i `hydromassage` (Tabela 10). `w` is the power of one appliance in watts. It replies the \
         installed load (kW), each term, D, and the `category` of Tabelas 1A to 1C (`system` 127/220, the default, or 220/380) with its breaker, \
         copper cable and its aluminium alternative, conduit and earthing conductor: by the installed load up to 25 kW, by D above, `null` where the table ends (75 kW; D of 76 \
         or 82 kVA). Not covered: the poles, boxes and motor limits of Tabela 1, Tabela 1D, and the starting of motors (Tabela 12) \
         (`not_covered`). It changes nothing",
        demand,
    ),
    other(
        "building_demand",
        ui_msg!("Building Demand"),
        "{utility? | standard?, dwellings: [{count, area | demand | grade}], common?: {class: kW}, common_demand?, special?, commercial?, \
         premises?: {use: m²}, as_printed?} the demand of a building of dwellings, for its supply, by the method of a `utility` or a \
         `standard` (each the `building_demand` section of a utility's amendment or a country's code; the project's own, as it \
         changed it, where neither is given: CELESC N-321.0003, CEMIG ND-5.2, FECOERGS REGD 035.01.06, HIDROPAN RIC BT 2014, \
         Spain's ITC-BT-10, Portugal's RTIEBT 803.2.4.3, France's NF C 14-100 (SéQuélec GP 16) and the US NEC 220.84; any other is \
         refused until its entry is added). Given neither, it is the method of the utility's amendment or the country's code the \
         project is held to (`building_code {discipline: electrical, set | amendments}`), and refused when it holds none. D = factor · F(n) · d + common + special + \
         commercial + premises: d is one dwelling's demand, by the `area` (m²) of each group (the mean area weighted by `count`, \
         looked up in the method's table, an area between two rows taking the next one up) or, where the method takes it, each group's `demand` or a \
         `grade` naming one (ITC-BT-10: basic, elevated; RTIEBT: 1 room, 2-6 rooms, 7+ rooms; GP 16: student, 1-2 rooms, 3-5 rooms, \
         6+ rooms); F(n) the method's diversity factor, an equivalent number of dwellings, or n times a `coefficient` for each \
         dwelling where the method prints one (RTIEBT, GP 16, NEC 220.84, which so weigh the sum of the dwellings' demands); factor \
         its constant (1.2 for Celesc, Fecoergs and Hidropan, 1.4 for Cemig), on the common areas too where the method says (Celesc). \
         `common` is the common areas' installed load in kW by class (Celesc: lighting, outlets), turned into demand by the method's \
         bands; `common_demand` the common areas' demand worked out apart (lifts, pumps), `special` loads that count whole (an electric \
         vehicle charging station), `commercial` the shops' demand and `premises` floor areas by use where the method gives a load \
         per m² (ITC-BT-10: commercial, garage_natural, garage_forced), all in the method's `unit` (kVA, or kW for ITC-BT-10). Tables \
         are as printed, with errata where other standards print the same table otherwise (`errata` says which were taken; \
         `as_printed` uses the printed values). It replies each term, the demand, the `entrance` its table gives for it (breaker and \
         conductors; `null` without a table or outside it), the `sources`, `notes` and `not_covered`. \
         It changes nothing",
        building_demand,
    ),
    other(
        "water_size",
        ui_msg!("Size Cold Water Pipes"),
        "{fixtures?: {wc, lav, sink, shower, laundry: count}, flow?, method?: weights|sum, dn?, length?, fittings?: {elbow90, elbow45, \
         tee_through, tee_side, gate, globe, check: count}, pressure?, rise?} a cold water pipe of PVC soldável as NBR 5626 asks. The \
         flow is `flow` (L/s), or the design flow of the `fixtures` by the `method` the project chooses: weights (the empirical \
         method, Q = 0.3 √ΣP, never more than the fixtures' own flows; the default) or sum (every fixture at once). The fixture \
         flows and weights are Tigre's (Manual Técnico, page 198), not the standard's; `wc` is the WC with a flush tank only (a flush-valve WC \
         is not in the table here). Without `dn` it replies the smallest DN chosen by speed alone (3 m/s at most; the pressure is \
         not used to choose it); with `dn`, whether that pipe keeps the speed. The head loss is Darcy-Weisbach (Colebrook, PVC at \
         20 °C) over `length` (mm) plus the equivalent length of the `fittings`; with `pressure` (kPa, dynamic, upstream) and `rise` \
         (mm, up) it replies the pressure left at the end, 10 kPa at least at a point of use, and `ok` covers both; without `pressure` \
         `ok` is the speed alone (`ok_covers` says which). It changes nothing",
        water_size,
    ),
    other(
        "reservoir_size",
        ui_msg!("Size Water Reservation"),
        "{daily_l? | people?, per_person_l?, days?, fire_l?, house?, lower_percent?, compartments?, fill_flow?, pumps?, towers?, \
         smallest_l?, peak_l?} the reservation of a building as NBR 5626:2020 asks. The day's consumption is `daily_l` (litres), or \
         `people` times `per_person_l`: the standard gives no litres per person, so it is the project's own assumption and the reply \
         says so. The potable volume is `days` of it (1 by default, 24 h being the least; 3 at most unless the project shows how the \
         quality is kept) and `fire_l` is kept apart and added (the project's and the fire brigade's, not the standard's). The reply \
         has the refill flow (the day's consumption in 6 h, or 3 h with `house`, a single-object house) and checks each of one kind \
         (current requirement, historical reference, engineering practice, configurable assumption): `fill_flow` (L/s) against that \
         flow, `compartments` of an elevated reservoir (2 at least, a house excepted), `smallest_l` against `peak_l` (the greatest peak \
         over a normal maintenance), `pumps` (2 independent at least) and, with `towers` of 2 or more, the spare pump. A check whose \
         input is not given is `pending` and never stops the others; `ok` is that none failed. `lower_percent` splits the potable \
         volume between the lower and the upper reservoir, a choice of the project's; the usual split is only a suggestion. It \
         leaves out the pump's head and the recalque pipe. It changes nothing",
        reservoir_size,
    ),
    other(
        "storm_size",
        ui_msg!("Size a Storm Drain"),
        "{kind: downpipe|horizontal, area?, rainfall?, flow?, outlet?: edge|funnel, gutter?, length?, slope?, inside?} a storm drain as \
         NBR 10844 asks. The flow is `flow` (L/min), or the rain on `area` (m², as the standard counts a roof) at `rainfall` (mm/h; \
         150 by default, which the standard allows for up to 100 m² only: above that `rainfall` is required): Q = I·A/60. A `downpipe` (condutor vertical) takes the inner diameter of the \
         standard's Figure 3 abacuses by Q, the water depth in the gutter `gutter` (50 to 100 mm), its `length` (mm, 0.3 m or more) \
         and the gutter's `outlet` (edge: sharp-edged, the default; funnel); 70 mm inside at least. A `horizontal` drain takes \
         Manning at two thirds full (n 0.011, PVC only, from the standard's Table 2) at its `slope` (a fraction, 0.005 at least): the inner \
         diameter it needs, and with `inside` (mm) whether that pipe carries the flow. Off the abacuses (more than 150 mm inside) \
         nothing is read. A key that does not apply to the `kind`, or `flow` together with `area`, is an error. \
         It changes nothing",
        storm_size,
    ),
    other(
        "library",
        ui_msg!("Library"),
        "{kind?, name?} the project's library with its ids and GUIDs, as elements have them: each type (`kind` \
         `type:wall`, `type:door`, `type:beam`…), material, picture, object, parameter, view filter and template \
         (`view-filter`, `view-template`), phase, phase filter, design option set and design option (`option-set`, \
         `design-option`, named `set: option`), variant and input (`object-variant`, `object-input`, named \
         `object: name`); and `parts`, what entries hold that has its own id and GUID: each type's layers and each object's \
         forms and symbols (`kind` `layer`, `form`, `symbol`; `name` the type's or the object's). Wherever a command takes \
         an entry by name, its GUID does too",
        library,
    ),
    other(
        "select_by_id",
        ui_msg!("Select by ID"),
        "{text} the elements a list names, each by its id, its GUID (dashes and braces or not) or its IFC GlobalId, \
         separated by spaces, commas, semicolons or lines: `ids` found, each once in the order named, `missing` (what named \
         none), and `plan` and `extent` ([[x, y], [x, y]] mm), the level's plan that shows them and where; it selects nothing \
         itself, a front end does",
        select_by_id,
    )
    .menu("Manage > Select by ID"),
    other(
        "ids_of",
        ui_msg!("IDs of Selection"),
        "{ids: [id or GUID, …]} what names each element: its `id`, its `guid`, its `ifc` GlobalId, its `category` and its \
         `name` (or type, number, mark)",
        ids_of,
    )
    .menu("Manage > IDs of Selection"),
    other(
        "select_instances",
        ui_msg!("Select All Instances"),
        "{ids?: [id or GUID, ...], category?, type?, object?, variant?, within?: [id or GUID, ...]} \
         instances of the selected elements' types, or of a browser type (`category` and `type`, or `object` and `variant`). \
         Returns `ids` in model order. With `within`, only those candidates are considered (empty means none); \
         omit it for the entire project. This query changes neither the model nor undo history",
        select_instances,
    ),
    other(
        "find_select",
        ui_msg!("Find and Select"),
        "{criteria?: {mode?: auto | all | any, rules: [{field, op?, value?}, ...]}, within?: [id or GUID, ...], fields?: bool, choices?: field, sample?: id or GUID} \
         read matching ids without changing the model or selection. Auto accepts alternatives for the same field and requires all different fields. \
         Category keys include *, 2d and 3d. Operators: equal (default), not_equal, contains, not_contains, starts_with, ends_with, less, \
         less_or_equal, greater, greater_or_equal, is_empty, is_not_empty. Values are strings, lengths in mm, areas in m², volumes in m³. \
         Ask for fields, the choices of a field, or values of an example element. Omit within for the entire project",
        find_select,
    ),
    other(
        "filter_selection",
        ui_msg!("Filter"),
        "{ids: [id or GUID, …], by?, keep?: [value, …]} Filter on a selection: `groups` [{value, count, ids}, …], \
         the values `by` takes among the elements (by default `Category`, whose values are categories' keys: wall, door, \
         detail_line…; else a parameter as `fields` lists them, values as schedules show them, `\"\"` for none), and \
         `fields`, the parameters every one of them has, to filter by. With `keep`, `ids`: those holding one of its values, \
         the selection to keep; it selects nothing itself, a front end does",
        filter_selection,
    ),
    other(
        "elements",
        ui_msg!("Elements"),
        "{category?, level?, field?, value?, host?, room?, bounds?: [[min x,y,z],[max x,y,z]], limit?, offset?} elements with their `id` (six digits, what commands take) and `guid` (made once, \
         never changed), fields and derived values (length, height, area_m2…; a component's `room`, the GUID of the room \
         its object's room calculation point, else its insertion point, is in); what an element points at (its level, host, \
         view…) it holds by GUID. Wherever a command takes an element, its id or its GUID will do. `field` is one its category's \
         schedule has (`Type`, `Mark`, a project parameter), and `value` what it holds: text in any case, a number (mm, m² for \
         an area), yes or no, or `\"\"` for text holding none; without `value`, those holding one (a yes or no reads no when unset). \
         `host` is an element (id or GUID) whose hosted elements to list: the doors and windows in a wall, a component on a \
         wall's, floor's, ceiling's or roof's face or on a reference plane, the reinforcing bars in a beam, column, footing or \
         floor, a railing along a stair or a ramp; `room` is a room (id or GUID) whose components to list: those its volume \
         holds, as an element's `room` field shows. `structuralframing` lists the framing members a plugin materialized \
         (`framing_members`), with `role`, `section`, `length`, `volume_m3`, `mass_kg`, `key`, `host` and `system`; \
         `framingsystem` lists their systems (kind, host or path, rule and members). `bounds` keeps elements whose 3D bounds \
         intersect the box in internal mm and reports those without bounds before paging",
        elements,
    ),
    other(
        "carrier_fill",
        ui_msg!("Check Measured Carrier Fill"),
        "{id:conduit or cable tray id|GUID, profile:nbr5410_2004|ru_sp76_2016_max_fill, areas:[mm²,…], inside_diameter?:mm, enclosure?:blind_box|lidded_box, inside_width?:mm, inside_depth?:mm} check maximum fill from the type's clear_section or from explicit measurements. Give one positive area including the insulation and sheath per cable or conductor. NBR takes a round conduit. SP 76 takes a rectangular box with an enclosure. The result includes count, capacity and whether it fits",
        carrier::carrier_fill,
    ),
    other_files(
        "catalogue_export",
        ui_msg!("Export ODS Catalogue"),
        "{path:ODS} export conduit, cable tray, wire and cable geometry types with their library GUIDs to an editable ODS workbook",
        catalogue::catalogue_export,
        Files::Write,
    ),
    edit_files(
        "catalogue_import",
        ui_msg!("Import ODS Catalogue"),
        "{path:ODS} apply the first sheet of a catalogue_export workbook. Keep GUIDs for existing types and leave them blank for new types. Dimensions in millimetres. One undo step",
        catalogue::catalogue_import,
        Files::Read,
    ),
    other_files(
        "odt_template",
        ui_msg!("Fill ODT Template"),
        "{template:ODT, path:ODT, fields:{name:string,…}} copy one ODT and replace only existing text:variable-set values. Every named variable must occur exactly once; computed text:formula fields are left untouched. Other XML, styles, images, links and manual text are preserved; the template and project are unchanged. Writes atomically; at most 256 fields, 256 ZIP entries, 32 MiB content.xml and 256 MiB input/output",
        writer::odt_template,
        Files::Write,
    ),
    other_files(
        "odt_set",
        ui_msg!("Copy ODT Document Set"),
        "{templates:[ODT/ODM,…], path:new directory, fields:{name:string,…}} copy up to 32 linked ODT/ODM documents. Rewrites section links to copied members and validates referenced sections. Fills named variables wherever present. Publishes the complete set into a new directory. Up to 256 MiB total input and output",
        writer::odt_set,
        Files::Write,
    ),
    other_files(
        "bcf_read",
        ui_msg!("Read BCF Issues"),
        "{path} list topics, viewpoints, cameras and named components in a BCF 2.1 or 3.0 archive",
        crate::bcf::read,
        Files::Read,
    ),
    edit_files(
        "bcf_view",
        ui_msg!("Open BCF Viewpoint"),
        "{path, topic:GUID, viewpoint?:GUID} create a project 3D view from this BCF viewpoint (the topic's first camera if omitted); return view id, selected elements and unresolved component references",
        crate::bcf::open,
        Files::Read,
    ),
    other_files(
        "clash_export",
        ui_msg!("Export Clash Report"),
        "{a:[categories], b:[categories], links?:false, exclude?:[link names, paths or GUIDs], path, version?:2.1|3.0} run clash and write a BCF topic and viewpoint per clash; returns the topic count and check report",
        crate::clash::export,
        Files::Write,
    ),
    other(
        "clash",
        ui_msg!("Clash Detection"),
        "{a:[categories], b:[categories], links?:false, exclude?:[link names, paths or GUIDs]} check pairs of tessellated closed solids. Reports overlapping volume in mm3, source GUIDs, link participation and skipped geometry. Linked checks include host against links and separate link instances against each other, one level deep",
        crate::clash::command,
    ),
    other(
        "sun",
        ui_msg!("Sun Position"),
        "{date: YYYY-MM-DD, time: HH:MM[:SS], utc_offset_minutes?: 0, latitude?, longitude?} geometric solar altitude and azimuth clockwise from true north, in degrees, using NOAA's approximation. The observer is the active project's WGS84 position unless latitude and longitude (east positive) are both given. A sun directly above or below has no azimuth",
        crate::sun::command,
    ),
];
