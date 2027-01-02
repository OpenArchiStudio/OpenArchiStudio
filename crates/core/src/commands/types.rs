//! Element types and their layers, and steel.

use super::*;

pub(super) fn edit_type(s: &mut Session, p: &Value) -> R {
    let c = "type";
    let cat = category(&string(c, p, "category")?.ok_or_else(|| bad(c, "`category` is required: wall, floor, ceiling, door or window"))?);
    let name = string(c, p, "name")?.filter(|n| !n.trim().is_empty()).ok_or_else(|| bad(c, "`name` is required"))?;
    if p.get("clear_section").is_some() && !matches!(cat.as_str(), "conduit" | "cabletray") {
        return Err(bad(c, "`clear_section` is for a conduit or cable tray type"));
    }
    let (thickness, width, height, sill) = (num(c, p, "thickness")?, num(c, p, "width")?, num(c, p, "height")?, num(c, p, "sill")?);
    // A stair type's `profile` is its risers' (straight or slanted), not a steel section.
    if !matches!(cat.as_str(), "structuralcolumn" | "beam")
        && ["profile", "shape", "outline", "web", "flange", "radius"]
            .iter()
            .any(|key| !absent(p.get(key)) && !(cat == "stair" && *key == "profile"))
    {
        return Err(bad(c, "a steel section is for a structural column's or a beam's type"));
    }
    let need = |what: &str| bad(c, format!("a new {cat} type needs `{what}`"));
    if p.get("steps").is_some() && cat != "column" {
        return Err(bad(c, "section changes are for rectangular columns"));
    }
    let m = s.model_mut();
    let t = match cat.as_str() {
        "wall" => {
            let wall_section: Option<crate::wall_section::Section> = match p.get("wall_section") {
                None => m.types.wall.get(&name).and_then(|t| t.wall_section.clone()),
                Some(value) => serde_json::from_value(value.clone()).map_err(|e| bad(c, e.to_string()))?,
            };
            if let Some(section) = &wall_section {
                section.check().map_err(|e| bad(c, e))?;
            }
            let given = p.get("curtain").filter(|v| !v.is_null());
            let was = m.types.wall.get(&name).and_then(|t| t.curtain.clone());
            let t = if given.is_some() || was.is_some() {
                if thickness.is_some() || p.get("layers").is_some_and(|v| !v.is_null()) {
                    return Err(bad(
                        c,
                        "a curtain wall's thickness is worked out from its panels and mullions: it has no `thickness` or `layers` to give",
                    ));
                }
                let curtain = match given {
                    Some(v) => crate::curtain::from_params(m, v).map_err(|e| bad(c, e))?,
                    None => was.unwrap_or_default(),
                };
                let thickness = crate::curtain::envelope(m, &curtain).map_or(0.0, |(front, back)| front + back);
                WallType { wall_section, thickness, layers: Vec::new(), curtain: Some(curtain), framing: None }
            } else {
                let (thickness, layers) =
                    layered(c, p, m.types.wall.get(&name).map(|t| (t.thickness, t.layers.as_slice())), thickness, &need)?;
                // Its framing type: given, or none (`null`), or as it was.
                let framing = match p.get("framing") {
                    None => m.types.wall.get(&name).and_then(|t| t.framing.clone()),
                    Some(Value::Null) => None,
                    Some(Value::String(f)) => {
                        if !m.types.framing.contains_key(f)
                            && let Some(preset) = crate::framing::preset(m, f)
                        {
                            m.types.framing.insert(f.clone(), preset);
                        }
                        Some(f.clone())
                    }
                    Some(_) => return Err(bad(c, "`framing` is a framing type's name, or null for none")),
                };
                WallType { wall_section, thickness, layers, curtain: None, framing }
            };
            m.types.wall.insert(name.clone(), t.clone());
            if t.framing.is_some() {
                crate::framing::mark_framed(m, &name);
            }
            crate::framing::sync_wall_types(m);
            json!(m.types.wall.get(&name).cloned().unwrap_or(t))
        }
        "framingsystem" => {
            let old = m.types.framing_system.get(&name).cloned();
            let mut t = old.unwrap_or_default();
            if let Some(kind) = string(c, p, "kind")? {
                t.kind = SystemKind::parse(&kind).ok_or_else(|| {
                    let names: Vec<&str> = SystemKind::ALL.iter().map(|k| k.name()).collect();
                    bad(c, format!("`kind` is one of {}, got `{kind}`", names.join(", ")))
                })?;
            }
            for (key, slot) in [
                ("spacing", &mut t.spacing),
                ("thickness", &mut t.thickness),
                ("depth", &mut t.depth),
                ("header_height", &mut t.header_height),
            ] {
                if let Some(v) = num(c, p, key)? {
                    *slot = Some(v);
                }
            }
            if let Some(v) = num(c, p, "density")? {
                t.density = Some(v);
            }
            for (key, slot) in [("material", &mut t.material), ("direction", &mut t.direction), ("framing_type", &mut t.framing_type)] {
                if let Some(v) = string(c, p, key)? {
                    *slot = Some(v);
                }
            }
            if let Some(v) = p.get("sections").filter(|v| !v.is_null()) {
                t.sections = serde_json::from_value(v.clone()).map_err(|e| bad(c, format!("`sections`: {e}")))?;
            }
            if t.framing_type.as_deref().unwrap_or("").trim().is_empty() {
                return Err(bad(
                    c,
                    "a Framing System type needs a Framing Rule (`framing_type`); make one with \
                     `type {category: \"framing\", name: ...}` or in Project Browser > Objects > Framing Rules",
                ));
            }
            m.types.framing_system.insert(name.clone(), t.clone());
            json!(t)
        }
        "floor" => {
            let (thickness, layers) =
                layered(c, p, m.types.floor.get(&name).map(|t| (t.thickness, t.layers.as_slice())), thickness, &need)?;
            let framing = match p.get("framing") {
                None => m.types.floor.get(&name).and_then(|t| t.framing.clone()),
                Some(Value::Null) => None,
                Some(Value::String(f)) => {
                    if !m.types.framing.contains_key(f)
                        && let Some(preset) = crate::framing::preset(m, f)
                    {
                        m.types.framing.insert(f.clone(), preset);
                    }
                    Some(f.clone())
                }
                Some(_) => return Err(bad(c, "`framing` is a framing type's name, or null for none")),
            };
            let tangent_arcs = match p.get("tangent_arcs") {
                v if absent(v) => m.types.floor.get(&name).is_some_and(|t| t.tangent_arcs),
                _ => flag(c, p, "tangent_arcs")?,
            };
            let t = FloorType { thickness, layers: with_structure(thickness, layers), framing, tangent_arcs };
            m.types.floor.insert(name.clone(), t.clone());
            json!(t)
        }
        "toposolid" => {
            let (thickness, layers) =
                layered(c, p, m.types.toposolid.get(&name).map(|t| (t.thickness, t.layers.as_slice())), thickness, &need)?;
            let t = FloorType { thickness, layers, ..Default::default() };
            m.types.toposolid.insert(name.clone(), t.clone());
            json!(t)
        }
        "door" | "window" => {
            let map = if cat == "door" { &mut m.types.door } else { &mut m.types.window };
            let old = map.get(&name).cloned();
            let op = match string(c, p, "operation")? {
                Some(name) => operation(c, &name)?,
                None => old.as_ref().and_then(|t| t.operation),
            };
            let t = OpeningType {
                width: width.or(old.as_ref().map(|t| t.width)).ok_or_else(|| need("width"))?,
                height: height.or(old.as_ref().map(|t| t.height)).ok_or_else(|| need("height"))?,
                sill: sill.or(old.as_ref().map(|t| t.sill)).unwrap_or(if cat == "window" { 900.0 } else { 0.0 }),
                operation: op,
            };
            map.insert(name.clone(), t);
            json!(t)
        }
        "column" | "structuralcolumn" | "footing" => {
            let types = match cat.as_str() {
                "structuralcolumn" => &mut m.types.structural_column,
                "footing" => &mut m.types.footing,
                _ => &mut m.types.column,
            };
            let old = types.get(&name).cloned();
            let section = steel(c, p, &cat, old.as_ref().and_then(|t| t.profile.as_ref()))?;
            let (width, depth) = section.size(width, num(c, p, "depth")?);
            let width = width.or(old.as_ref().map(|t| t.width)).ok_or_else(|| need("width"))?;
            let round = match section.round() {
                Some(r) => r,
                None => match p.get("round") {
                    v if absent(v) => old.as_ref().is_some_and(|t| t.round),
                    _ => flag(c, p, "round")?,
                },
            };
            let depth = if round { width } else { depth.or(old.as_ref().map(|t| t.depth)).unwrap_or(width) };
            let profile = section.profile(old.as_ref().map(|t| (t.width, t.depth)), (width, depth));
            let sides = match p.get("sides") {
                Some(Value::Null) => None,
                Some(v) => Some(serde_json::from_value::<u16>(v.clone()).map_err(|_| bad(c, "sides must be an integer"))?),
                None => old.as_ref().and_then(|t| t.sides).filter(|_| round),
            };
            let steps = match p.get("steps") {
                None => old.as_ref().map(|t| t.steps.clone()).unwrap_or_default(),
                Some(Value::Null) => Vec::new(),
                Some(v) => serde_json::from_value(v.clone()).map_err(|why| bad(c, format!("column steps: {why}")))?,
            };
            let material = string(c, p, "material")?.or(old.map(|t| t.material)).unwrap_or_default();
            let t = ColumnType { width, depth, round, sides, profile, material, steps };
            t.check_steps(&cat).map_err(|why| bad(c, why))?;
            types.insert(name.clone(), t.clone());
            json!(t)
        }
        // A beam's or another run's: a section `width` across by `depth` deep, or round; made of a material.
        run if crate::model::RUN_CATEGORIES.contains(&run) => {
            let types = m.types.runs.entry(cat.clone()).or_default();
            let old = types.get(&name).cloned();
            let section = steel(c, p, &cat, old.as_ref().and_then(|t| t.profile.as_ref()))?;
            let (width, depth) = section.size(width, num(c, p, "depth")?);
            let width = width.or(old.as_ref().map(|t| t.width)).ok_or_else(|| need("width"))?;
            let round = match section.round() {
                Some(r) => r,
                None => match p.get("round") {
                    v if absent(v) => old.as_ref().is_some_and(|t| t.round),
                    _ => flag(c, p, "round")?,
                },
            };
            let depth = if round { width } else { depth.or(old.as_ref().map(|t| t.depth)).ok_or_else(|| need("depth"))? };
            // A section from the catalogue is steel unless it says.
            let steel_by_default = matches!(section, Steel::Catalogue(..)).then(|| steel_material(&m.language, &m.materials));
            let profile = section.profile(old.as_ref().map(|t| (t.width, t.depth)), (width, depth));
            if let Some(p) = profile.as_ref().filter(|p| p.shape == crate::profiles::Shape::Outline) {
                p.check(c, width, depth, round)?;
            }
            let clear_section = match p.get("clear_section") {
                Some(v) => serde_json::from_value(v.clone()).map_err(|e| bad(c, format!("`clear_section`: {e}")))?,
                None => old.as_ref().and_then(|t| t.clear_section),
            };
            let material = string(c, p, "material")?.or(old.map(|t| t.material)).or(steel_by_default.flatten()).unwrap_or_default();
            let t = crate::model::RunType { width, depth, round, material, profile, clear_section };
            types.insert(name.clone(), t.clone());
            json!(t)
        }
        "roof" => {
            let (thickness, layers) = layered(c, p, m.types.roof.get(&name).map(|t| (t.thickness, t.layers.as_slice())), thickness, &need)?;
            let framing = match p.get("framing") {
                None => m.types.roof.get(&name).and_then(|t| t.framing.clone()),
                Some(Value::Null) => None,
                Some(Value::String(f)) => {
                    if !m.types.framing.contains_key(f)
                        && let Some(preset) = crate::framing::preset(m, f)
                    {
                        m.types.framing.insert(f.clone(), preset);
                    }
                    Some(f.clone())
                }
                Some(_) => return Err(bad(c, "`framing` is a framing type's name, or null for none")),
            };
            let t = RoofType { thickness, layers: with_structure(thickness, layers), framing };
            m.types.roof.insert(name.clone(), t.clone());
            json!(t)
        }
        "shell" => {
            let (thickness, layers) =
                layered(c, p, m.types.shell.get(&name).map(|t| (t.thickness, t.layers.as_slice())), thickness, &need)?;
            let t = crate::model::ShellType { thickness, layers: with_structure(thickness, layers) };
            m.types.shell.insert(name.clone(), t.clone());
            json!(t)
        }
        "ramp" => {
            let old = m.types.ramp.get(&name).cloned().unwrap_or_default();
            let (thickness, layers) = layered(c, p, Some((old.thickness, old.layers.as_slice())), thickness, &need)?;
            let choice = |key: &str| p.get(key).filter(|v| !absent(Some(*v))).cloned();
            let t = crate::model::RampType {
                thickness,
                layers,
                solid: match p.get("solid") {
                    v if absent(v) => old.solid,
                    _ => flag(c, p, "solid")?,
                },
                material: string(c, p, "material")?.unwrap_or(old.material),
                plan: match choice("plan") {
                    None => old.plan,
                    Some(v) => {
                        let mut all = serde_json::to_value(old.plan).map_err(|e| bad(c, e))?;
                        merge(&mut all, &v);
                        serde_json::from_value(all)
                            .map_err(|e| bad(c, format!("`plan` is {{below, same, above}}, each as a stair type's: {e}")))?
                    }
                },
                line_visible: string(c, p, "line_visible")?.unwrap_or(old.line_visible),
                line_hidden: string(c, p, "line_hidden")?.unwrap_or(old.line_hidden),
                fill: string(c, p, "fill")?.unwrap_or(old.fill),
                arrow: match choice("arrow") {
                    None => old.arrow,
                    Some(v) => serde_json::from_value(v)
                        .map_err(|_| bad(c, "`arrow` is \"open\", \"filled\", \"hollow\", \"tick\" or \"none\""))?,
                },
                walk_start: match choice("walk_start") {
                    None => old.walk_start,
                    Some(v) => serde_json::from_value(v).map_err(|_| bad(c, "`walk_start` is \"none\", \"dot\" or \"circle\""))?,
                },
                cut_mark: match choice("cut_mark") {
                    None => old.cut_mark,
                    Some(v) => {
                        serde_json::from_value(v).map_err(|_| bad(c, "`cut_mark` is \"zigzag\", \"double\", \"straight\" or \"wave\""))?
                    }
                },
                walk_rounded: match p.get("walk_rounded") {
                    v if absent(v) => old.walk_rounded,
                    _ => flag(c, p, "walk_rounded")?,
                },
            };
            m.types.ramp.insert(name.clone(), t.clone());
            json!(t)
        }
        "stair" => {
            let old = m.types.stair.get(&name).cloned().unwrap_or_default();
            let part = |key: &str, was: f64| num(c, p, key).map(|v| v.unwrap_or(was));
            let t = crate::model::StairType {
                waist: part("waist", old.waist)?,
                free_waist:match p.get("free_waist"){v if absent(v)=>old.free_waist,_=>flag(c,p,"free_waist")?,},
                waist_start:part("waist_start",old.waist_start)?,
                tread_gap:part("tread_gap",old.tread_gap)?,
                riser_gap:part("riser_gap",old.riser_gap)?,
                tread_thickness: part("tread_thickness", old.tread_thickness)?,
                riser_thickness: part("riser_thickness", old.riser_thickness)?,
                nosing: part("nosing", old.nosing)?,
                stringer_width: part("stringer_width", old.stringer_width)?,
                stringer_depth: part("stringer_depth", old.stringer_depth)?,
                // Its rules and how it shows in plan: what is given is merged into what it has, null taking a rule off.
                rules: match p.get("rules") {
                    v if absent(v) => old.rules,
                    Some(v) if v.is_object() => {
                        let mut all = serde_json::to_value(old.rules).map_err(|e| bad(c, e))?;
                        merge(&mut all, v);
                        serde_json::from_value(all).map_err(|e| bad(c, format!("`rules` is {{riser_min, riser_max, going_min, going_max, step_min, step_max, ratio_min, ratio_max, sum_min, sum_max, pitch_min, pitch_max, landing_min, walk_offset_min}}, each a number or null: {e}")))?
                    }
                    _ => return Err(bad(c, "`rules` is the rules to set, by name: {riser_max: 180, pitch_max: null, …}")),
                },
                plan: match p.get("plan") {
                    v if absent(v) => old.plan,
                    Some(v) if v.is_object() => {
                        let mut all = serde_json::to_value(old.plan).map_err(|e| bad(c, e))?;
                        merge(&mut all, v);
                        serde_json::from_value(all).map_err(|e| bad(c, format!("`plan` is {{below, same, above}}, each break_visible_hidden, no_break_visible, below_visible, above_visible, no_break_hidden, above_hidden, below_hidden, break_all_visible, break_hidden_visible or not_shown: {e}")))?
                    }
                    _ => return Err(bad(c, "`plan` is how it shows on each plan: {below, same, above}")),
                },
                numbers: match p.get("numbers") {
                    v if absent(v) => old.numbers,
                    _ => flag(c, p, "numbers")?,
                },
                line_visible: string(c, p, "line_visible")?.unwrap_or(old.line_visible),
                line_hidden: string(c, p, "line_hidden")?.unwrap_or(old.line_hidden),
                fill: string(c, p, "fill")?.unwrap_or(old.fill),
                profile: match p.get("profile") {
                    v if absent(v) => old.profile,
                    Some(v) => serde_json::from_value(v.clone())
                        .map_err(|_| bad(c, "`profile` is \"square\" or \"slanted\" (the riser leaning back by the `nosing`)"))?,
                    None => old.profile,
                },
                start_tread: match p.get("start_tread") {
                    v if absent(v) => old.start_tread,
                    _ => flag(c, p, "start_tread")?,
                },
                end_tread: match p.get("end_tread") {
                    v if absent(v) => old.end_tread,
                    _ => flag(c, p, "end_tread")?,
                },
                carriage_width: part("carriage_width", old.carriage_width)?,
                carriage_depth: part("carriage_depth", old.carriage_depth)?,
                post: part("post", old.post)?,
                material: string(c, p, "material")?.unwrap_or(old.material),
                tread_cover: part("tread_cover", old.tread_cover)?,
                riser_cover: part("riser_cover", old.riser_cover)?,
                cover_nosing: part("cover_nosing", old.cover_nosing)?,
                cover_side: part("cover_side", old.cover_side)?,
                cover_material: string(c, p, "cover_material")?.unwrap_or(old.cover_material),
                construction: match p.get("construction") {
                    v if absent(v) => old.construction,
                    Some(v) => Some(serde_json::from_value(v.clone()).map_err(|_| {
                        bad(c, "`construction` is \"monolithic\", \"stringers\", \"carriage\" (one stringer down the middle) or \"treads\" (treads fixed in a wall)")
                    })?),
                    None => old.construction,
                },
                landing_stringers: match p.get("landing_stringers") {
                    v if absent(v) => old.landing_stringers,
                    _ => flag(c, p, "landing_stringers")?,
                },
                finish_profile: match p.get("finish_profile") {
                    v if absent(v) => old.finish_profile,
                    Some(v) => serde_json::from_value(v.clone())
                        .map_err(|_| bad(c, "`finish_profile` is \"square\", \"rounded\", \"chamfered\" or \"bullnose\""))?,
                    None => old.finish_profile,
                },
                arrow: match p.get("arrow") {
                    v if absent(v) => old.arrow,
                    Some(v) => serde_json::from_value(v.clone())
                        .map_err(|_| bad(c, "`arrow` is \"open\", \"filled\", \"hollow\", \"tick\" or \"none\""))?,
                    None => old.arrow,
                },
                walk_start: match p.get("walk_start") {
                    v if absent(v) => old.walk_start,
                    Some(v) => {
                        serde_json::from_value(v.clone()).map_err(|_| bad(c, "`walk_start` is \"none\", \"dot\" or \"circle\""))?
                    }
                    None => old.walk_start,
                },
                walk_rounded: match p.get("walk_rounded") {
                    v if absent(v) => old.walk_rounded,
                    _ => flag(c, p, "walk_rounded")?,
                },
                cut_mark: match p.get("cut_mark") {
                    v if absent(v) => old.cut_mark,
                    Some(v) => serde_json::from_value(v.clone())
                        .map_err(|_| bad(c, "`cut_mark` is \"zigzag\", \"double\", \"straight\" or \"wave\""))?,
                    None => old.cut_mark,
                },
            };
            m.types.stair.insert(name.clone(), t.clone());
            json!(t)
        }
        // A railing type: its rails, posts and balusters, and panel, each list given whole (`[]` or null, none); or the
        // older kind's height and baluster spacing. With rails, its height is the top of the highest.
        "railing" => {
            let old = m.types.railing.get(&name).cloned().unwrap_or_default();
            fn part<T: serde::de::DeserializeOwned + Default>(c: &str, p: &Value, key: &str, old: T, shape: &str) -> Result<T, String> {
                match p.get(key) {
                    None => Ok(old),
                    Some(Value::Null) => Ok(T::default()),
                    Some(v) => serde_json::from_value(v.clone()).map_err(|e| bad(c, format!("`{key}` is {shape}: {e}"))),
                }
            }
            let rails = part(
                c,
                p,
                "rails",
                old.rails,
                "[{name, role?: top|handrail|intermediate, shape?: rectangle|circle, width, depth?, height, offset?, material?, bend?, corner?, extend_start?, extend_end?, extend_along?, params?}, …]",
            )?;
            let posts = part(
                c,
                p,
                "posts",
                old.posts,
                "[{name, kind?: post|baluster, shape?, width, depth?, spacing, steps?, skip_ends?, at_nodes?, skip_landings?, flight_ends?, justify?, shift?, single?, bottom?: rail, bottom_offset?, top?: rail, top_offset?, offset?, material?, params?}, …]",
            )?;
            let panel =
                part(c, p, "panel", old.panel, "{thickness, offset?, bottom?, top?: rail, top_gap?, side_gap?, material?, params?}")?;
            let height = height.or((old.height > 0.0).then_some(old.height));
            let mut t = RailingType {
                height: height.unwrap_or(0.0),
                spacing: num(c, p, "spacing")?.unwrap_or(old.spacing),
                rails,
                posts,
                panel,
                transition: part(c, p, "transition", old.transition, "\"continuous\", \"gooseneck\" or \"separate\"")?,
                extra: num(c, p, "extra")?.unwrap_or(old.extra),
                extension: num(c, p, "extension")?.unwrap_or(old.extension),
                plan: part(c, p, "plan", old.plan, "{below?, same?, above?}, each a way a stair shows in plan")?,
                line_visible: string(c, p, "line_visible")?.unwrap_or(old.line_visible),
                line_hidden: string(c, p, "line_hidden")?.unwrap_or(old.line_hidden),
            };
            if !t.rails.is_empty() {
                t.height = crate::railings::height(&t);
            } else if height.is_none() {
                return Err(need("height"));
            }
            m.types.railing.insert(name.clone(), t.clone());
            json!(t)
        }
        // A room type: the floor and the ceiling its rooms have of their own (`null`, none), and how far from their level.
        "room" => {
            let mut t = m.types.room.get(&name).cloned().unwrap_or_default();
            for (key, types, of) in [("floor", m.type_names("floor"), &mut t.floor), ("ceiling", m.type_names("ceiling"), &mut t.ceiling)] {
                match p.get(key) {
                    None => {}
                    Some(Value::Null) => *of = None,
                    Some(Value::String(n)) if types.contains(&n.as_str()) => *of = Some(n.clone()),
                    Some(v) => {
                        return Err(bad(
                            c,
                            format!("`{key}` is a {key} type of the project ({}) or null for none, not {v}", types.join(", ")),
                        ));
                    }
                }
            }
            // The colour its rooms are filled with on plans: red, green and blue, or null for no fill.
            if let Some(v) = p.get("colour") {
                t.colour = serde_json::from_value(v.clone())
                    .map_err(|_| bad(c, format!("`colour` is [red, green, blue], each 0 to 255, or null for no fill, not {v}")))?;
            }
            t.floor_offset = num(c, p, "floor_offset")?.unwrap_or(t.floor_offset);
            t.ceiling_offset = num(c, p, "ceiling_offset")?.unwrap_or(t.ceiling_offset);
            m.types.room.insert(name.clone(), t.clone());
            json!(t)
        }
        "curtainpanel" => {
            let old = m.types.curtain_panel.get(&name).cloned();
            let t = crate::curtain::CurtainPanelType {
                thickness: thickness.or(old.as_ref().map(|t| t.thickness)).ok_or_else(|| need("thickness"))?,
                material: string(c, p, "material")?.or(old.as_ref().map(|t| t.material.clone())).unwrap_or_default(),
                offset: num(c, p, "offset")?.or(old.as_ref().map(|t| t.offset)).unwrap_or(0.0),
            };
            m.types.curtain_panel.insert(name.clone(), t.clone());
            json!(t)
        }
        "mullion" | "cornermullion" => {
            let corner = cat == "cornermullion";
            let old = if corner { m.types.corner_mullion.get(&name).cloned() } else { m.types.mullion.get(&name).cloned() };
            let t = crate::curtain::MullionType {
                profile: crate::curtain::MullionProfile::Rectangular {
                    width: width.or(old.as_ref().map(|t| t.width())).ok_or_else(|| need("width"))?,
                    depth: num(c, p, "depth")?.or(old.as_ref().map(|t| t.depth())).ok_or_else(|| need("depth"))?,
                },
                offset_x: num(c, p, "offset_x")?.or(old.as_ref().map(|t| t.offset_x)).unwrap_or(0.0),
                offset_y: num(c, p, "offset_y")?.or(old.as_ref().map(|t| t.offset_y)).unwrap_or(0.0),
                material: string(c, p, "material")?.or(old.as_ref().map(|t| t.material.clone())).unwrap_or_default(),
                rotation: num(c, p, "rotation")?.or(old.as_ref().map(|t| t.rotation)).unwrap_or(0.0),
                auto_rotation: if absent(p.get("auto_rotation")) {
                    old.as_ref().is_some_and(|t| t.auto_rotation)
                } else {
                    flag(c, p, "auto_rotation")?
                },
            };
            let object = if corner { &mut m.types.corner_mullion } else { &mut m.types.mullion };
            object.insert(name.clone(), t.clone());
            json!(t)
        }
        "ceiling" => {
            let old = m.types.ceiling.get(&name).cloned();
            let (thickness, layers) = layered(c, p, old.as_ref().map(|t| (t.thickness, t.layers.as_slice())), thickness, &need)?;
            let t = CeilingType { thickness, grid: num(c, p, "grid")?.or(old.as_ref().map(|t| t.grid)).unwrap_or(0.0), layers };
            m.types.ceiling.insert(name.clone(), t.clone());
            json!(t)
        }
        // A framing type: the fields given, over the type's own (a new one's, the defaults).
        "framing" => {
            let mut v = json!(m.types.framing.get(&name).cloned().unwrap_or_default());
            for (k, val) in p.as_object().into_iter().flatten().filter(|(k, _)| !matches!(k.as_str(), "category" | "name")) {
                v[k] = val.clone();
            }
            let t: crate::framing::FramingType = serde_json::from_value(v).map_err(|e| bad(c, format!("a framing type: {e}")))?;
            m.types.framing.insert(name.clone(), t.clone());
            // The wall types framed with it: their framed layer as deep as it.
            crate::framing::sync_wall_types(m);
            json!(t)
        }
        // An opening surround: the fields given, whole, over its own.
        "openingsurround" => {
            let mut v = json!(m.types.opening_surround.get(&name).cloned().unwrap_or_default());
            for (k, val) in p.as_object().into_iter().flatten().filter(|(k, _)| !matches!(k.as_str(), "category" | "name")) {
                v[k] = if val.is_null() && matches!(k.as_str(), "outside" | "inside") { json!({}) } else { val.clone() };
            }
            let t: crate::surround::Surround = serde_json::from_value(v).map_err(|e| bad(c, format!("an opening surround: {e}")))?;
            m.types.opening_surround.insert(name.clone(), t.clone());
            json!(t)
        }
        other => {
            return Err(bad(
                c,
                format!(
                    "`{other}` has no types; use wall, floor, ceiling, door, window, column, structural column, footing, beam, \
                     strip footing, pipe, conduit, cable tray, wire, down conductor, earthing conductor, cable, roof, railing, room, \
                     curtain panel, mullion, corner mullion, framing or opening surround"
                ),
            ));
        }
    };
    Ok(json!({"category": cat, "name": name, "type": t}))
}

/// What `type`'s params say of a structural type's steel section (`profiles.rs`).
pub(super) enum Steel {
    /// Nothing but, perhaps, plates: it keeps the section it has, those plates changed.
    Unsaid(Option<crate::model::Profile>),
    /// `shape: rectangle`: none, a plain rectangle (or round).
    Plain(bool),
    /// `profile`: one of the catalogue's, its width and depth with it.
    Catalogue(f64, f64, crate::model::Profile),
    /// `shape` and its plates.
    Shape(crate::model::Profile),
}

impl Steel {
    /// The width and depth the type takes: the catalogue's, else those given.
    pub(super) fn size(&self, width: Option<f64>, depth: Option<f64>) -> (Option<f64>, Option<f64>) {
        match self {
            Steel::Catalogue(w, d, _) => (Some(*w), Some(*d)),
            Steel::Shape(p) if p.shape == crate::profiles::Shape::Outline => {
                let [x, y, a, b] = crate::geom::ring_box(&p.outline, 0.);
                (width.or(Some(a - x)), depth.or(Some(b - y)))
            }
            _ => (width, depth),
        }
    }

    /// Whether the section makes the type round (a pipe) or not; none when it says nothing.
    pub(super) fn round(&self) -> Option<bool> {
        match self {
            Steel::Unsaid(_) => None,
            Steel::Plain(round) => Some(*round),
            Steel::Catalogue(..) => Some(false),
            Steel::Shape(p) => Some(p.shape == crate::profiles::Shape::Chs),
        }
    }

    /// The type's section once its size is `now` (it was `was`): a catalogue's name stays only while its size does.
    pub(super) fn profile(self, was: Option<(f64, f64)>, now: (f64, f64)) -> Option<crate::model::Profile> {
        match self {
            Steel::Unsaid(Some(mut p)) => {
                if was != Some(now) {
                    p.name.clear();
                    p.fit_outline(now.0, now.1);
                }
                Some(p)
            }
            Steel::Unsaid(None) | Steel::Plain(_) => None,
            Steel::Catalogue(_, _, p) => Some(p),
            Steel::Shape(mut p) => {
                p.fit_outline(now.0, now.1);
                Some(p)
            }
        }
    }
}

/// The library's steel, `Metal` in the project's language, if it has it: what a section of the catalogue is made of.
pub(super) fn steel_material(language: &Language, materials: &BTreeMap<String, crate::model::Material>) -> Option<String> {
    Some(language.word("Metal").to_string()).filter(|x| materials.contains_key(x))
}

/// A structural column's or a beam's steel section from `type`'s params, over the one it has (`old`): `profile` names one of
/// the catalogue's, `shape` makes one with its plates (`web`, `flange`, `thickness`, `radius`) and whether it is `turned`,
/// `shape: rectangle` takes it away; plates and `turned` alone change the one it has.
pub(super) fn steel(c: &str, p: &Value, cat: &str, old: Option<&crate::model::Profile>) -> Result<Steel, String> {
    use crate::profiles::{Shape, catalogue};
    let plates = ["web", "flange", "thickness", "radius"];
    let said = |k: &str| !absent(p.get(k));
    if said("outline") && (cat != "beam" || said("profile")) {
        return Err(bad(c, "an outline is for a beam type without a catalogue profile"));
    }
    if !matches!(cat, "structuralcolumn" | "beam") {
        if said("profile") || said("shape") || said("turned") {
            return Err(bad(
                c,
                format!("a steel section (`profile`, `shape`, `turned`) is for a structural column's or a beam's type, not a {cat}'s"),
            ));
        }
        return Ok(Steel::Unsaid(None));
    }
    let plate = |k: &str| -> Result<Option<f64>, String> {
        match num(c, p, k)? {
            Some(x) if x < 0.0 => Err(bad(c, format!("`{k}` must be a length of 0 or more, got {x}"))),
            x => Ok(x),
        }
    };
    if let Some(name) = string(c, p, "profile")? {
        if said("shape") || said("turned") || plates.iter().any(|k| said(k)) {
            return Err(bad(c, "`profile` names a section of the catalogue: give it alone, or `shape` and its plates"));
        }
        let (w, d, profile) = catalogue(&name).ok_or_else(|| {
            bad(
                c,
                format!("`{name}` isn't in the catalogue (IPE 80 to 600, HEA and HEB 100 to 600); give `shape` and its plates to make it"),
            )
        })?;
        return Ok(Steel::Catalogue(w, d, profile));
    }
    let shape = match string(c, p, "shape")? {
        None => None,
        Some(w) if matches!(w.trim().to_lowercase().as_str(), "rectangle" | "rectangular" | "none" | "round") => {
            if let Some(k) = plates.iter().chain(&["turned", "outline"]).find(|k| said(k)) {
                return Err(bad(c, format!("a {w} section has no `{k}`; give `shape` I, U, L, T, RHS or CHS")));
            }
            return Ok(Steel::Plain(w.trim().eq_ignore_ascii_case("round")));
        }
        Some(w) => {
            Some(Shape::parse(&w).ok_or_else(|| bad(c, format!("`shape` is I, U, L, T, RHS, CHS, outline or rectangle, not `{w}`")))?)
        }
    };
    let mut base = match (shape, old) {
        (Some(shape), _) => crate::model::Profile {
            outline: Vec::new(),
            shape,
            name: String::new(),
            web: 0.0,
            flange: 0.0,
            thickness: 0.0,
            radius: 0.0,
            turned: false,
        },
        (None, Some(o)) => o.clone(),
        (None, None) => {
            if let Some(k) = plates.iter().chain(&["turned", "outline"]).find(|k| said(k)) {
                return Err(bad(c, format!("`{k}` is a steel section's: give `shape` (I, U, L, T, RHS or CHS) or `profile`")));
            }
            return Ok(Steel::Unsaid(None));
        }
    };
    if base.shape == Shape::Outline {
        if cat != "beam" {
            return Err(bad(c, "outline sections are for beams"));
        }
        if let Some(v) = p.get("outline").filter(|_| said("outline")) {
            if !v.as_array().is_some_and(|a| (3..=512).contains(&a.len())) {
                return Err(bad(c, "an outline has 3 to 512 corners"));
            }
            base.outline = serde_json::from_value(v.clone()).map_err(|e| bad(c, format!("invalid section outline: {e}")))?;
        }
        if base.outline.is_empty() {
            return Err(bad(c, "the outline shape needs an outline of [x,y] pairs"));
        }
    } else if said("outline") {
        return Err(bad(c, "an outline needs the outline section shape"));
    }
    let takes: &[&str] = match base.shape {
        Shape::I | Shape::U | Shape::T => &["web", "flange", "radius"],
        Shape::L => &["thickness", "radius"],
        Shape::Rhs | Shape::Chs => &["thickness"],
        Shape::Outline => &[],
    };
    if let Some(k) = plates.iter().find(|k| said(k) && !takes.contains(k)) {
        let list: Vec<String> = takes.iter().map(|t| format!("`{t}`")).collect();
        return Err(bad(c, format!("a {} section takes {}, not `{k}`", base.shape.word(), list.join(", "))));
    }
    let changed = plates.iter().any(|k| said(k));
    let mut profile = base;
    profile.web = plate("web")?.unwrap_or(profile.web);
    profile.flange = plate("flange")?.unwrap_or(profile.flange);
    profile.thickness = plate("thickness")?.unwrap_or(profile.thickness);
    profile.radius = plate("radius")?.unwrap_or(profile.radius);
    if said("turned") {
        profile.turned = flag(c, p, "turned")?;
    }
    Ok(match shape {
        Some(_) => Steel::Shape(profile),
        None if said("outline") => Steel::Shape(profile),
        None => {
            if changed {
                profile.name.clear();
            }
            Steel::Unsaid(Some(profile))
        }
    })
}

/// A layered type's thickness and layers from `type`'s params, over the one named that way already
/// (`old`). With layers, it's as thick as they are; a new thickness alone goes to its first
/// structure layer (else its thickest).
/// A floor's or a roof's layers, with a real structure layer when it holds only a thickness: `frame` and the layer table see
/// the same type.
pub(super) fn with_structure(thickness: f64, mut layers: Vec<Layer>) -> Vec<Layer> {
    if layers.is_empty() {
        layers.push(Layer { thickness, ..Layer::default() });
    }
    layers
}

pub(super) fn layered(
    c: &str,
    p: &Value,
    old: Option<(f64, &[Layer])>,
    thickness: Option<f64>,
    need: &dyn Fn(&str) -> String,
) -> Result<(f64, Vec<Layer>), String> {
    let layers: Option<Vec<Layer>> = match p.get("layers") {
        v if absent(v) => None,
        Some(v @ Value::Array(a)) if a.len() <= crate::model::MAX_LAYERS => {
            Some(serde_json::from_value(v.clone()).map_err(|e| bad(c, format!("`layers`: {e}")))?)
        }
        Some(_) => return Err(bad(c, format!("`layers` is a list of at most {} layers", crate::model::MAX_LAYERS))),
        None => None,
    };
    // Each layer at a place it had keeps its id and GUID.
    let layers = layers.map(|mut new| {
        crate::library::keep_parts(&mut old.map(|(_, l)| l.to_vec()).unwrap_or_default(), &mut new);
        new
    });
    match (layers, thickness) {
        (Some(layers), given) if !layers.is_empty() => {
            let sum: f64 = layers.iter().map(|l| l.thickness).sum();
            if let Some(t) = given.filter(|t| (t - sum).abs() > 1e-6) {
                return Err(bad(c, format!("its layers add up to {sum} mm, not the {t} mm given")));
            }
            Ok((sum, layers))
        }
        (Some(_), None) => Err(need("thickness")),
        (Some(_), Some(t)) => Ok((t, Vec::new())),
        (None, Some(t)) => {
            let mut layers = old.map(|(_, l)| l.to_vec()).unwrap_or_default();
            if let Some((was, _)) = old.filter(|(_, l)| !l.is_empty()) {
                let core = layers.iter().position(|l| l.function == crate::model::Function::Structure);
                let k = core.or_else(|| (0..layers.len()).max_by(|a, b| layers[*a].thickness.total_cmp(&layers[*b].thickness)));
                if let Some(l) = k.and_then(|k| layers.get_mut(k)) {
                    l.thickness += t - was;
                    if l.thickness <= 0.0 {
                        return Err(bad(c, format!("at {t} mm its structure would be {} mm thick; change its layers", l.thickness)));
                    }
                }
            }
            Ok((t, layers))
        }
        (None, None) => old.map(|(t, l)| (t, l.to_vec())).ok_or_else(|| need("thickness")),
    }
}
