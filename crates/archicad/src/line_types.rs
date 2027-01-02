//! AC27 line attributes. A definition uses one period, with independent
//! lists of dots, dashes and local vector primitives, in arbitrary order.
use super::*;
use openarchistudio_core::{
    lines::{LinePattern, LineStyle, Segment},
    pen::Pen,
};

fn definition(v: Data<'_>) -> Result<(usize, String, Option<LinePattern>)> {
    let name = v.text(55)?.trim().to_string();
    require(!name.is_empty(), "empty line type")?;
    let off = 59 + 2 * v.int(55)?;
    let v = Data(v.0.get(off..).ok_or("short line type")?);
    let index = v.int(2)?;
    let kind = v.short(59)?;
    if kind == 1 {
        return Ok((index, name, None));
    }
    require(matches!(kind, 2 | 3), "unknown line type")?;
    let model_size = match v.short(61)? {
        1 => false,
        2 => true,
        _ => return Err("unknown line scale".into()),
    };
    let k = if model_size { 1000. } else { 1. };
    let length = v.number(43)? * k;
    let height = v.number(51)? * k;
    require(length.is_finite() && length > 0., "invalid line period")?;
    let mut dashes = Vec::new();
    let mut strokes = Vec::new();
    let count = v.short(163)?;
    require((1..=64).contains(&count), "line primitive groups")?;
    let block = Data(v.bytes(169, v.int(165)?)?);
    let mut pos = 0;
    for _ in 0..count {
        let op = block.short(pos + 4)?;
        let n = block.short(pos + 6)?;
        let stride = match op {
            1 | 2 => 1,
            3 => 2,
            7 | 11 => 3,
            9 => 4,
            12 => 5,
            _ => return Err(format!("unknown line primitive {op}")),
        };
        require(n > 0 && n <= 4096 && n % stride == 0, "line primitive coordinates")?;
        pos += 8;
        for _ in 0..n / stride {
            let at = |i: usize| block.number(pos + 8 * i).map(|x| x * k);
            let x = at(0)?;
            match op {
                1 => strokes.push([[x, -height / 2.], [x, height / 2.]]),
                2 if kind == 2 => dashes.push((x, 0.)),
                3 if kind == 2 => dashes.push((x, at(1)?)),
                3 => strokes.push([[x, 0.], [x + at(1)?, 0.]]),
                7 => strokes.push([[x, at(1)?], [x + at(2)?, at(1)?]]),
                9 => strokes.push([[x, at(1)?], [at(2)?, at(3)?]]),
                11 | 12 => {
                    let (y, r) = (at(1)?, at(2)?);
                    let tau = std::f64::consts::TAU;
                    let (a, sweep) = if op == 11 {
                        (0., tau)
                    } else {
                        let a = block.number(pos + 24)?;
                        let b = block.number(pos + 32)?;
                        (a, (b - a).rem_euclid(tau))
                    };
                    let steps = (48. * sweep / tau).ceil().max(2.) as usize;
                    let point = |j| {
                        let t = a + sweep * (j as f64) / (steps as f64);
                        [x + r * t.cos(), y + r * t.sin()]
                    };
                    for j in 0..steps {
                        strokes.push([point(j), point(j + 1)]);
                    }
                }
                _ => return Err("unsupported line primitive for type".into()),
            }
            pos += stride * 8;
            require(strokes.len() <= 1024 && dashes.len() <= openarchistudio_core::lines::MAX_SEGMENTS / 2, "line type complexity")?;
        }
    }
    let segments = if kind == 2 {
        dashes.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut segments = Vec::new();
        // Dots and bars can arrive in separate groups. Positions are
        // offsets in a repeat, not lengths of successive spaces.
        for (i, &(x, width)) in dashes.iter().enumerate() {
            let next = dashes.get(i + 1).map_or(length + dashes[0].0, |p| p.0);
            require(x >= 0. && x < length && width >= 0., "line dash outside period")?;
            // A native dot occupies a short segment of the repeat. A bar
            // may end exactly at the next mark, including across the seam.
            let mark = if width <= 1e-5 { Segment::Dot } else { Segment::Dash(width) };
            let gap = next - x - mark.length();
            segments.push(mark);
            if gap.abs() > 4. * f64::EPSILON * length {
                segments.push(Segment::Space(gap));
            }
        }
        segments
    } else {
        require(dashes.is_empty(), "mixed line pattern")?;
        vec![Segment::Symbol { length, strokes }]
    };
    let p = LinePattern { segments, model_size };
    p.check(&name)?;
    Ok((index, name, Some(p)))
}

#[test]
fn dot_and_touching_bar_keep_the_source_period() {
    let mut data = vec![0; 61];
    data[55] = 1;
    data[59] = b'L';
    let mut v = vec![0; 169];
    v[43..51].copy_from_slice(&0.7f64.to_le_bytes());
    v[59] = 2;
    v[61] = 1;
    v[163] = 1;
    v[165] = 40;
    v.extend([0, 0, 0, 0, 3, 0, 4, 0]);
    v.extend([0., 0., 0.2, 0.5].into_iter().flat_map(f64::to_le_bytes));
    data.extend(v);
    let pattern = definition(Data(&data)).unwrap().2.unwrap();
    assert!(matches!(pattern.segments.as_slice(), [Segment::Dot, Segment::Space(_), Segment::Dash(_)]));
    assert!((pattern.segments.iter().map(Segment::length).sum::<f64>() - 0.7).abs() < 1e-12);
    let last = data.len() - 8;
    data[last..].copy_from_slice(&0.6f64.to_le_bytes());
    assert!(definition(Data(&data)).is_err());
}

impl Project<'_> {
    pub(super) fn line_types(&mut self) -> Result<()> {
        for &id in self.db.ids("line-type") {
            self.progress.check()?;
            let (index, name, pattern) = match definition(self.db.get(id)) {
                Ok(value) => value,
                Err(e) => {
                    self.report.skip("line type", id, &e);
                    continue;
                }
            };
            let m = self.session.model_mut();
            let free = |s: &str| {
                !m.line_styles.contains_key(s)
                    && !m.line_patterns.contains_key(s)
                    && !s.eq_ignore_ascii_case(openarchistudio_core::lines::SOLID)
            };
            let mut key = name.clone();
            let mut i = 1;
            while !free(&key) {
                i += 1;
                key = format!("{name} ({i})");
            }
            let pattern = pattern.map(|p| {
                m.line_patterns.insert(key.clone(), p);
                key.clone()
            });
            let style = LineStyle { pen: Pen::FINE, color: [0; 3], pattern };
            style.check(&key, &m.line_patterns)?;
            m.line_styles.insert(key.clone(), style);
            self.line_types.insert(index, key);
        }
        Ok(())
    }
}
