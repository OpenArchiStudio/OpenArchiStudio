//! Versioned object source mapping. Both import and authoring share this boundary.
//! The caller validates the result against the project model before installing it.
pub mod formula;
pub mod model_options;
pub mod number;
pub mod transform;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
pub const MAX_PACKAGE: usize = 64 << 20;
pub const MAX_OBJECTS: usize = 10_000;
pub const VERSION: u64 = 2;
/// A package manifest records the transfer status of every member. A standalone
/// object uses the same object schema whether it is loose or packaged.
pub const PACKAGE_VERSION: u64 = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TransferStatus {
    Converted,
    Partial,
    Static,
}

impl TransferStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Converted => "converted",
            Self::Partial => "partial",
            Self::Static => "static",
        }
    }
}

/// Provenance survives editing and re-export without embedding a script,
/// a machine-specific directory or a link back to the original library.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LibrarySource {
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub guid: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub revision: String,
    pub status: TransferStatus,
}

impl LibrarySource {
    pub fn check(&self) -> Result<(), String> {
        if self.name.trim().is_empty()
            || self.name.len() > 4096
            || self.name.contains(['/', '\\'])
            || self.name.chars().any(char::is_control)
            || [&self.guid, &self.revision]
                .into_iter()
                .any(|id| id.len() > 256 || !id.bytes().all(|c| c.is_ascii_alphanumeric() || b"-_.:{}".contains(&c)))
        {
            return Err("invalid library source".into());
        }
        Ok(())
    }
}

pub fn source_status(definition: &Value) -> Result<&'static str, String> {
    let Some(value) = definition.get("library_source") else { return Ok("native") };
    let source: LibrarySource = serde_json::from_value(value.clone()).map_err(|e| format!("invalid library source: {e}"))?;
    source.check()?;
    Ok(source.status.as_str())
}

/// Capacity of one native object, shared by conversion and model validation.
/// These are counts of stored records. Byte, work and nesting limits still apply.
pub const MAX_PARAMETERS: usize = 4096;
pub const MAX_FORMS: usize = 4096;
pub const MAX_SYMBOLS: usize = 8192;
pub const MAX_LOCALS: usize = 16_384;
pub const MAX_TEXT_TYPES: usize = 256;
/// A path is walked linearly, independently of the cost of triangulating a face.
pub const MAX_LINE_POINTS: usize = 256;

/// Each circular boundary contributes its actual number of chords.
pub const FILL_DISC_SIDES: usize = 24;
pub const MAX_LOOP_POINTS: usize = 1024;
/// The ordinary ring count is still available for very large filled regions.
pub const MAX_LOOPS: usize = 256;
/// Allow more boundaries when the entire fill remains small enough to solve
/// as one sketch. Never split the hatch or introduce edges between holes.
pub const MAX_COMPACT_FILL_POINTS: usize = 4096;
pub const fn max_fill_loops(points: usize) -> usize {
    if points <= MAX_COMPACT_FILL_POINTS { 512 } else { MAX_LOOPS }
}

/// The project reader polls cancellation and reports progress on its own
/// thread. Workers share counters only, never the caller's closures.
pub struct LibraryWatch<'a> {
    pub cancelled: &'a dyn Fn() -> bool,
    /// Placements processed, placements found in the libraries, calculation steps.
    pub converting: &'a dyn Fn(usize, usize, usize),
}

impl<'a> LibraryWatch<'a> {
    pub fn new(cancelled: &'a dyn Fn() -> bool) -> Self {
        Self { cancelled, converting: &|_, _, _| {} }
    }
}

/// Leave capacity for interactive work. Conversion and validation run in
/// separate phases, with at most one in-flight definition per worker.
/// Use at most half the available processors, up to eight workers. The
/// process can reserve additional capacity by requesting a smaller pool.
pub fn library_parallelism() -> usize {
    let available = std::thread::available_parallelism().map_or(1, |n| n.get());
    let limit = (available / 2).clamp(1, 8);
    std::env::var("OPENARCHISTUDIO_LIBRARY_THREADS")
        .ok()
        .and_then(|s| s.parse::<std::num::NonZeroUsize>().ok())
        .map_or(limit, |n| limit.min(n.get()))
}

const FIELDS: &[(&str, &str)] = &[
    ("id", "library_id"),
    ("names", "localized_names"),
    ("inputs", "parameters"),
    ("variants", "types"),
    ("body", "forms"),
    ("plan", "symbols"),
    ("parts", "nested"),
    ("placements", "nested_instances"),
];

fn fields(value: &mut Value, keys: &[(&str, &str)], writing: bool) -> Result<(), String> {
    let data = value.as_object_mut().ok_or("object record expected")?;
    for &(native, internal) in keys {
        let (from, to) = if writing { (internal, native) } else { (native, internal) };
        if let Some(v) = data.remove(from)
            && data.insert(to.into(), v).is_some()
        {
            return Err(format!("duplicate field {native}"));
        }
    }
    Ok(())
}

// Descend only through the typed part records. Variant names, input names and
// user values may contain any of the same words and must never be rewritten.
fn map_definition(v: &mut Value, writing: bool, depth: usize) -> Result<(), String> {
    if depth > 32 {
        return Err("object parts nested too deeply".into());
    }
    fields(v, FIELDS, writing)?;
    if let Some(inputs) = v.get(if writing { "inputs" } else { "parameters" }).and_then(Value::as_array)
        && inputs.iter().any(|input| input["kind"] == "familytype")
    {
        return Err("use variant for an object selection input".into());
    }
    if let Some(parts) = v.get_mut(if writing { "parts" } else { "nested" }).and_then(Value::as_array_mut) {
        for part in parts {
            if part.get("family").is_some() {
                return Err("use object for a part definition".into());
            }
            if let Some(child) = part.get_mut("object") {
                map_definition(child, writing, depth + 1)?;
            }
        }
    }
    if let Some(items) = v.get_mut(if writing { "placements" } else { "nested_instances" }).and_then(Value::as_array_mut) {
        for item in items {
            if ["family", "type", "params"].iter().any(|key| item.get(*key).is_some()) {
                return Err("use object, variant and values for a part placement".into());
            }
        }
    }
    Ok(())
}

/// Partial edits use the same fields as a complete definition.
pub fn decode_fields(v: &mut Value) -> Result<(), String> {
    map_definition(v, false, 0)
}

/// Inline definitions can omit the source version and take their name from the command.
/// They still use the same field names and validation as current source files.
pub fn decode_inline(mut v: Value) -> Result<Value, String> {
    if v.get("oas").is_some() {
        return decode(v);
    }
    decode_fields(&mut v)?;
    Ok(v)
}

/// Embedded objects inherit their name and version from the project.
pub fn encode_fields(v: &mut Value) -> Result<(), String> {
    map_definition(v, true, 0)
}

pub fn decode(mut v: Value) -> Result<Value, String> {
    let version = v.as_object_mut().ok_or("object definition expected")?.remove("oas").and_then(|v| v.as_u64());
    if version != Some(VERSION) {
        return Err("unsupported OAS version".into());
    }
    decode_fields(&mut v)?;
    source_status(&v)?;
    if !v["name"].as_str().is_some_and(|s| !s.trim().is_empty()) {
        return Err("missing object name".into());
    }
    Ok(v)
}

pub fn encode(mut definition: Value) -> Result<Value, String> {
    encode_fields(&mut definition)?;
    definition["oas"] = json!(VERSION);
    Ok(definition)
}

// Reproducible content revision for comparison. Integrity is checked separately by ZIP.
pub fn revision(source: &Value) -> String {
    let hash = source.to_string().bytes().fold(0xcbf29ce484222325u64, |h, byte| (h ^ u64::from(byte)).wrapping_mul(0x100000001b3));
    format!("{hash:016x}")
}
