//! Archicad ROF FDB containers. All offsets are relative to a checked
//! block. Never follow references outside the file or execute library code.
//! Format notes: https://www.innerscene.com/tools/pln-file-format
//! QuickLZ level 1: https://github.com/ReSpeak/quicklz/blob/master/Format.md

use super::{Result, require};
use openarchistudio_core::progress::Progress;
use std::collections::{HashMap, HashSet};

pub(super) type Id = u128;

// Binary fields are little endian. Treat ids as opaque byte strings.
#[derive(Clone, Copy)]
pub(super) struct Data<'a>(pub &'a [u8]);
impl<'a> Data<'a> {
    pub fn bytes(self, i: usize, n: usize) -> Result<&'a [u8]> {
        self.0.get(i..i.saturating_add(n)).ok_or_else(|| "truncated block".into())
    }
    fn array<const N: usize>(self, i: usize) -> Result<[u8; N]> {
        self.bytes(i, N)?.try_into().map_err(|_| "truncated field".into())
    }
    pub fn id(self, i: usize) -> Result<Id> {
        Ok(Id::from_be_bytes(self.array(i)?))
    }
    pub fn byte(self, i: usize) -> Result<usize> {
        Ok(self.array::<1>(i)?[0] as usize)
    }
    pub fn short(self, i: usize) -> Result<usize> {
        Ok(u16::from_le_bytes(self.array(i)?) as usize)
    }
    pub fn int(self, i: usize) -> Result<usize> {
        Ok(u32::from_le_bytes(self.array(i)?) as usize)
    }
    fn long(self, i: usize) -> Result<usize> {
        usize::try_from(u64::from_le_bytes(self.array(i)?)).map_err(|_| "invalid offset".into())
    }
    pub fn real(self, i: usize) -> Result<f64> {
        Ok(f64::from_le_bytes(self.array(i)?))
    }
    pub fn number(self, i: usize) -> Result<f64> {
        let x = self.real(i)?;
        require(x.abs() < 1e5, "coordinate")?;
        Ok(x)
    }
    pub fn mm(self, i: usize) -> Result<f64> {
        Ok(super::round(self.number(i)? * 1000.))
    }
    pub fn point<const N: usize>(self, i: usize) -> Result<[f64; N]> {
        let mut p = [0.; N];
        for (j, x) in p.iter_mut().enumerate() {
            *x = self.mm(i + j * 8)?;
        }
        Ok(p)
    }
    pub fn text(self, i: usize) -> Result<String> {
        let n = self.int(i)?;
        require(n <= 65536, "string length")?;
        let words: Vec<_> = self.bytes(i + 4, 2 * n)?.as_chunks::<2>().0.iter().map(|p| u16::from_le_bytes([p[0], p[1]])).collect();
        String::from_utf16(&words).map_err(|_| "invalid UTF-16".into())
    }
    fn block(self, i: usize) -> Result<Data<'a>> {
        require(self.bytes(i, 2)? == b"BL", "block header")?;
        let len = self.int(i + 2)?.checked_mul(16).ok_or("block extent")?;
        require(len > 0, "empty block")?;
        Ok(Data(self.bytes(i, len)?))
    }
}

// Decode one independent QuickLZ chunk. References can overlap the output.
fn quicklz(src: Data<'_>, limit: usize, out: &mut Vec<u8>) -> Result<usize> {
    let flag = src.byte(0)?;
    let (packed, size, mut pos) = if flag & 2 == 0 { (src.byte(1)?, src.byte(2)?, 3) } else { (src.int(1)?, src.int(5)?, 9) };
    require(flag & 0xfc == 0x44 && packed >= pos && (1..=limit).contains(&size), "QuickLZ header")?;
    let src = Data(src.bytes(0, packed)?);
    if flag & 1 == 0 {
        require(packed == size + pos, "literal length")?;
        out.extend_from_slice(src.bytes(pos, size)?);
        return Ok(packed);
    }
    let header = pos;
    let mut last = [usize::MAX; 4096];
    let mut cursor = out.len();
    let end = cursor + size;
    let mut control = 1;
    while out.len() < end {
        if control == 1 {
            control = src.int(pos)?;
            require(control >> 31 == 1, "QuickLZ control")?;
            pos += 4;
        }
        let start = out.len();
        let copy = control & 1 != 0;
        control >>= 1;
        if copy {
            let token = src.short(pos)?;
            pos += 2;
            let mut n = (token & 15) + 2;
            if n == 2 {
                n = src.byte(pos)?;
                pos += 1;
            }
            let base = last[token >> 4];
            require(base < start && (3..=end - start).contains(&n), "QuickLZ reference")?;
            if base + n <= start {
                out.extend_from_within(base..base + n);
            } else {
                for i in base..base + n {
                    out.push(out[i]);
                }
            }
        } else {
            out.push(src.byte(pos)? as u8);
            pos += 1;
        }
        let stop = if copy { start + 1 } else { start.saturating_sub(1) };
        while cursor < stop {
            let w = out[cursor] as usize | (out[cursor + 1] as usize) << 8 | (out[cursor + 2] as usize) << 16;
            last[(w ^ (w >> 12)) & 4095] = cursor;
            cursor += 1;
        }
        if copy {
            cursor = out.len();
        }
    }
    // QuickLZ pads the compressed body to at least nine bytes. A tiny
    // final chunk still occupies that space in the enclosing record.
    require(pos == packed || (pos < packed && packed == header + 9), "QuickLZ length")?;
    Ok(packed)
}

#[test]
fn short_compressed_tail_consumes_its_padding_only() {
    let mut out = vec![12];
    let chunk = [0x45, 12, 3, 0, 0, 0, 128, 11, 22, 33, 99, 88, 0x44, 4, 1, 44];
    let next = quicklz(Data(&chunk), 4, &mut out).unwrap();
    assert_eq!(next, 12);
    quicklz(Data(&chunk[next..]), 1, &mut out).unwrap();
    assert_eq!(out, [12, 11, 22, 33, 44]);
    for bad in [11, 13] {
        let mut bytes = chunk;
        bytes[1] = bad;
        assert!(quicklz(Data(&bytes), 3, &mut Vec::new()).is_err());
    }
    assert!(quicklz(Data(&chunk[..11]), 3, &mut Vec::new()).is_err());
}

// Large resources can span many chunks. Check actual headroom before
// allocating and bound decompression work independently of file length.
fn reserve(out: &mut Vec<u8>, size: usize, budget: &openarchistudio_core::memory::Budget) -> Result<()> {
    let extra = size.saturating_sub(out.capacity());
    if extra > 0 && budget.left().is_some_and(|room| extra as u64 > room) {
        return Err(format!("PLN: insufficient available memory for {} more bytes", extra));
    }
    out.try_reserve_exact(size.saturating_sub(out.len())).map_err(|e| e.to_string())
}

fn group(
    length: usize,
    mut read: impl FnMut(usize, usize, &mut Vec<u8>) -> Result<()>,
    buf: &mut Vec<u8>,
    remaining: &mut usize,
    budget: &openarchistudio_core::memory::Budget,
) -> Result<Vec<u8>> {
    // Keep only one packed chunk alongside the decoded records. A single
    // library group can span hundreds of megabytes, even in a small model.
    let mut take = |at: usize, n: usize, buf: &mut Vec<u8>| {
        require(at <= length && n <= length - at, "group extent")?;
        read(at, n, buf)
    };
    take(0, 32, buf)?;
    let x = Data(buf);
    require(x.id(0)? == 0x79a8a99645b44af3983833c33a061b06, "group signature")?;
    let (size, count) = (x.long(16)?, x.long(24)?);
    require(
        count > 0 && count <= (length - 32) / 7 && (count..=count.saturating_mul(1 << 20)).contains(&size) && size <= *remaining,
        "group size",
    )?;
    *remaining -= size;
    let mut out = Vec::new();
    reserve(&mut out, size, budget)?;
    let mut pos = 32;
    for _ in 0..count {
        take(pos, 4, buf)?;
        let n = Data(buf).int(0)?;
        pos += 4;
        take(pos, n, buf)?;
        let used = quicklz(Data(buf), (size - out.len()).min(1 << 20), &mut out)?;
        require(used == n, "group chunk")?;
        pos += n;
    }
    take(pos, 2, buf)?;
    require(out.len() == size && pos + 2 + Data(buf).short(0)? == length, "group trailer")?;
    Ok(out)
}

#[test]
fn group_reads_individual_chunks_and_bounds_the_trailer() {
    let mut packed = 0x79a8a99645b44af3983833c33a061b06_u128.to_be_bytes().to_vec();
    packed.extend(4_u64.to_le_bytes());
    packed.extend(2_u64.to_le_bytes());
    packed.extend([5, 0, 0, 0, 0x44, 5, 2, 1, 2, 5, 0, 0, 0, 0x44, 5, 2, 3, 4, 1, 0, 0]);
    let decode = |length| {
        let mut remaining = 4;
        group(
            length,
            |at, n, buf| {
                assert!(n <= 32 && at + n <= length);
                buf.clear();
                buf.extend_from_slice(&packed[at..at + n]);
                Ok(())
            },
            &mut Vec::new(),
            &mut remaining,
            &openarchistudio_core::memory::Budget::none(),
        )
    };
    assert_eq!(decode(packed.len()).unwrap(), [1, 2, 3, 4]);
    for len in 0..packed.len() {
        assert!(decode(len).is_err());
    }
}

fn payload(
    x: Data<'_>,
    archived: bool,
    remaining: &mut usize,
    budget: &openarchistudio_core::memory::Budget,
    check: &dyn Fn() -> Result<()>,
) -> Result<Option<Vec<u8>>> {
    let kind = x.byte(10)?;
    let (len, start) = if x.byte(9)? & 15 < 7 { (x.short(27)?, 29) } else { (x.int(27)?, 31) };
    let (size, at) = if kind == 132 { (len, start + 4) } else { (x.int(start)?, start + 8) };
    require(size <= *remaining, "payload exceeds decompression work budget")?;
    require(
        match kind {
            132 => size == len,
            133 => size <= len.saturating_mul(8),
            134 => size <= len.saturating_mul(256),
            _ => false,
        },
        "invalid payload encoding or expansion",
    )?;
    let src = x.bytes(at, len)?;
    // A project may carry an entire library. Bound each file before
    // reserving its decoded buffer, in addition to the project budgets.
    if archived && size > 128 << 20 {
        return Ok(None);
    }
    *remaining -= size;
    let mut out = Vec::new();
    reserve(&mut out, size, budget)?;
    match kind {
        132 => out.extend_from_slice(src),
        133 => {
            let mut input = src.iter().copied();
            while let Some(mask) = input.next() {
                if out.len().is_multiple_of(1 << 20) {
                    check()?;
                }
                require(out.len() < size, "trailing mask")?;
                for bit in 0..8.min(size - out.len()) {
                    out.push(if mask & (1 << bit) != 0 { input.next().ok_or("short mask")? } else { 0 });
                }
            }
        }
        134 => {
            let mut pos = 0;
            while pos < len {
                check()?;
                pos += quicklz(Data(&src[pos..]), (size - out.len()).min(1 << 18), &mut out)?;
            }
        }
        _ => return Err(format!("unsupported encoding {kind}")),
    }
    require(out.len() == size, "payload length")?;
    Ok(Some(out))
}

// The earlier placement descriptor links to parameter sets, but does
// not establish the later library identity at offsets 51 and 67.
pub(super) const EARLIER_PART: Id = 0x517528e9625eb742a364e6cbbd577440;

pub(super) fn role(id: Id) -> Option<&'static str> {
    Some(match id {
        0x0f4a4e6b52bc234ab0a211ab07918e26 => "fill-definition",
        0x1abab22742def348ae17b16c0dccab32 => "pen-set",
        0xe23fda6f758e3f4eb8c0d0c4777e5d4d => "layer",
        0x078cd82d1a67eb4a94f13b18279b5d63 => "layer-combination",
        0xc00e9f19182f2e49801d10870b49baae => "window-state",
        0x6b1d08b99ba07547a0f5dede27838248 => "window-frame",
        0x21e5a0f63b44da4eb20a7160cbe09115 => "plan-database",
        0x623bfe0d0da5434fb05cc99ed9f5aeed => "schedule-db",
        0x0a5253b81fb0b440ad9c8e855cb09a72 => "saved-view",
        0xf17d96895dd4784092789b637f992e7b => "navigator-clone",
        0x52d0f4ad0649594ca4f800f201bd2c46
        | 0xea44c1bf29bfed4e84aea176d97b815e
        | 0x8dadd69cbebd604baa1d1ae5697ece6e
        | 0x26383dd93144f5438797414e88ac85a6
        | 0x89e4f369fd89b242a0e77bc7843adbfb
        | 0xb6d3bb9388dfe54ca66453efbb9da4ac
        | 0x9f673b3df4ec6848a3d0f15befc2c914
        | 0xb1b2cb9f99e3894e9484659bb92c5648 => "project-map-folder",
        0xb5c95d947a054447be31aeafc88d4820 => "view-folder",
        0x918a8d050b97e54eb8082c7aaae75328 => "view-source",
        0x00651dd336c2ef469d1904273dd684fd => "view-options",
        0x5d4695626aca5a4381be315664f94477 => "projection-3d",
        0x900ac26a5e731843ae769e150277a99f => "projection-style",
        0xd9b366b174d4d148a084a9c5454305c2 => "view-projection",
        0x80df59a3a428e14c8c811d5b82d5e2e3 => "project-settings",
        0x9ab53efdf761924b9e49177ebc1e407f => "project-location",
        0xba3a19419ca44a47a747092239f8f5b6 => "sheet-index",
        0x43a3cddaf0476845b4e6303a08b519a2 => "index-definition",
        0xfdeb065080f11a4386598bb3e65075dd => "document-3d",
        0xc2bb4499e6c5e440a0a96ccc782f0e90 => "document-db",
        0xa577a69b48ab93468133e819cec8e262 => "interior-db",
        0xd9d1271d70167b4780da06e7c33ee262 => "interior-plane",
        0xab88df94e31ba94dad268e5dad5ad019 => "document-settings",
        0x15b15de369db4e4dac7f88062efde491 => "document-element",
        0x0c3b512f78dd6b4dace94ad592778170 => "interior-source",
        0x781918c8cfdd1846b67cdbc771fff3b7 => "worksheet",
        0xca1c7648254da541a1c30fe97a74ebd8 => "worksheet-db",
        0x9831cf0cf3d79a449df6c703ff87d6d4 => "view-layers",
        0x418c96f7b25df944b784653c640be6d8 => "view-pens",
        0x43c95c931b9cdb41a0514505c08d6093 => "view-dimensions",
        0x73463e2f7c275c4aa7e2f42614ab0971 => "dimension-standard",
        0x3893424df0b47e4d8c329e1af7490ad8 => "view-model",
        0xa94ef1ef9bc45a4fb46b5a2e8edbc6ea => "model-globals",
        0xd929163d0460a243ac6f13fc633bd933 => "view-renovation",
        0x311ba97124ef0f459572f9c92b33ed01 => "view-overrides",
        0x6ee35329038e3f4d9680a35cd2f9f847 => "view-plan-cut",
        0x9c55c7b6230fac47891ef83b3a8c9a91 => "view-structure",
        0x78cdb80670bb4a44a6034d8a2a61f781 => "view-scale",
        0xc61e38d752f7b449a2f31e1a7aaa2b15 => "view-zoom",
        0xe30734bafd8ab74e9f53f197ff35c20e => "linked-drawing",
        0x9ac5e679eea35f41bb0e20f2930f9405 => "drawing-source",
        0x66743b9812b0db43a637bc6f93076c34 => "book",
        0xc19717cfec694846b5c557f898ab530b => "subset",
        0xc9dc3b97f6e24f4685fb833be20f5de5 => "layout-node",
        0xd16a19f02ad5db4fa4e04806a12a7b7e => "navigator-set",
        0x049bbf10ce4dba4ebfb8367837adab35 => "publisher-item",
        0x07e797fa3ecb8a46949fe47f279fa71e => "publisher-name",
        0xf8c2c0213ca2f042a7b57d4f0c9d0fc0 => "publisher-options",
        0xa5450eaf37fb8e4d9132d739c85efb91 => "layout-link",
        0x736fb13919c440468ceb682d7a0e8ff9 => "layout-info",
        0x5111de930adce64fb39454d7430988b5 => "master-info",
        0xaace92200d502045b62a63403a643735 => "master-link",
        0xf2ee769dcfa7b243b09b6d83d9607baa => "master-node",
        0x77c780f02e1ddf4091b4c6169b14e516 => "navigator-data",
        0xb6524e7ff2b9c541866844dc0c515ad9 => "shell",
        0x17c853c655a84644aef424efb46271aa => "curtain-wall",
        0x42a7e656f989084aa470434d1d202db9 => "curtain-segment",
        0xbd19ff350a0a374289b8536f4b5d0d75 => "curtain-frame",
        0x3d2db16730c3d1408c43887d5c5e2b01 => "curtain-panel",
        0x79aa46679874ea4bbad8191cdad31d05 => "opening",
        0x6ef0a954293e304888803cf85eb0ad27 => "skylight",
        0xbae7ba61e451214c83c91d52c0d9c3b9 => "wall-frame",
        0x99090647a4070c4a9ce88f5ec70d87fb => "multi-roof",
        0x1ae65a4c17af854b93e0005c987d5f5b => "railing",
        0xd5d14bf595714e4e8833f307fef2e569 => "railing-node",
        0x9995f52972f9f744af1d1f24770725c3 => "railing-segment",
        0x14178fd9926df640b37cc63ba2c145b1 => "railing-point",
        0x1fe1c6a6774fb147a328f7ac3fa37a5f => "post",
        0x62125bbd6c31d24f8eff64f58d76308f => "panel",
        0xcda318ee84e4cb4e8579379013644fda => "railing-panel-profile",
        0x1d37e110f0976141abd15c890f6cfe14 => "pattern",
        0x9933f3121b116241ad9934ccf0713f46 => "inner-post",
        0x9a13a3f44455cf4fb9d4bd231992da4b => "baluster",
        0x04e7aa5246d7984482fb073339d44f38 => "baluster-set",
        0x9756eb59ba837848bdd460e7a3ffc9f5 => "toprail",
        0x9e6a18376e8a0044b0efc0545e4ac3bf => "handrail",
        0xf9501618bec1cc4f8581f4f4f756d906 => "rail",
        0x9d98dc1d6d8d8642ad6bcf46e9d7cb3a => "toprail-end",
        0xd1d5ae0cec97134d85a3bc42ec49c354 => "handrail-end",
        0x529622de07a5084ca81e536f20ad1660 => "rail-end",
        0x793053542b888547b6b247054ed0b0ff => "rail-link",
        0xed10259d1b36774fbadff6af6008b907 => "toprail-link",
        0xd4c915efc6a0c04b868eeb4b2625f50d => "handrail-link",
        0xe5385d96ad0ce44bb5024f5e907815dc => "dimension",
        0xcbee9357e232dd4fb216739ff6c806c4 => "witness",
        0x631df7a4b4c2e44bb7bd8b0a57651b73 => "witness-position",
        0x53345f7cb195ac4d9aa4ba1489c732f9 => "witness-text",
        0x0cb501161fa67c448b740f578c003d88 => "label",
        0x346130666af70f41991dc9ee97b541ec => "hatch",
        0x2b7b49f3fc11ae498424d933780bacce => "arc",
        0x968caa7416467747bdeb2f1b056d78cd => "elevation",
        0x10b74ffbc8089546a420a4c142e04d33 => "elevation-db",
        0x4ffc827e1f9320499e4dfccc8e879ac9 => "elevation-source",
        0xeafd54c11685674797edc1d7538a339d => "elevation-item",
        0xdd5545b08fa98847bdb1c4a0f7dcf754 => "section",
        0x509ae4f923d3a845bd880d6b82e6aa7a => "section-db",
        0xe8a778d0d06e2b458cb7189d702d0660 => "section-source",
        0xf7e137d2bc4d544e8cce9f1c3c7d2a8c => "interior-elevation",
        0xdb598755ea6a804bb47ffcd070b825cd => "picture",
        0x0d8e607a2b901d468cd9b63016765787 => "graphic-combination",
        0xf06074c56177324dac216305bd801bad => "graphic-rule",
        0x092a310a0071f945a0746cd90ea081eb => "graphic-assignment",
        0xfa461dd369f6424dbac2b9e67cfcf548 => "status-enumeration",
        0xbc5a56da9f4c044bac591c7ebac80cc9 => "status-option",
        0xd94bc14a4db49e46aada209d8a7ef7e2 => "selection-group",
        0xe2230b3e9b5c974b81c4fe065523ffcd => "renovation-filter",
        0x13ed39d61f3d88449e8aca46d074a14d => "renovation-book",
        0x156c197479f87942b7a8a86b36b57ae6 => "graphic-book",
        0x6c13b115d5559d489a8f05a216460e56 => "graphic-group",
        0xa29eeecf2eca1b46833c0ab3b7a24f3c => "schedule-item",
        0x4627086a5fc9eb41bc3dfa877db258d3 => "schedule-scheme",
        0xa3e625c3e26ebe45894b237752936606 => "component-scheme",
        0x3095068add4e554b9534e87158a7c2d0 => "surface-scheme",
        0x67a3ba1d3d55e64c947c8c24a18df8da => "wall-trim",
        0x5d2de9ad160b164988a4dbd9a73a34ae => "wall-gable",
        0x238ba24755f6fa49b2191511ca52c49a => "solid-operation",
        0xf5dae0a932095440b976d8f207bb865a => "wall-column",
        0x4926126852d146408c2d8880dfd880bf => "wall-junction",
        0x831738d5196ae84d9e522e04a3978db0 => "slab-column",
        0x6e03b09e992bb14db043051fb1817f47 => "wall-beam",
        0x5fc45972e3974a43bc9efe3bcf980947 => "beam-slab",
        0x6131ee92817eb24ca403b814edb2ae37 => "beam-junction",
        0x0500f6f7d035464387ab29e087ac0bbf => "beam-column",
        0xd45234e2b28afa47b6f198c2e65722ee => "list-item",
        0x0e4ce346847e0d49adcfbc13605e2224 => "list-definition",
        0xea2d06e2fbcfe6488b07a0eefac20d71 => "project-fields",
        0x313297c1cebd0d418ab87d628b449087 => "zone-category",
        0x2e33d03ae2ef1a4992a65b14bfdd7229 => "zone",
        0x93a4ef5691439649a0561f18c2e4efdf | super::embedded::ARCHIVED => "library-entry",
        0xe02affd5ddebb549a850b5cfe9e0b438 => "surface",
        0x9b5e0c2b5e608f4baaaecc166f03bee5 => "building",
        0x057dc524136d20458ffae7542785ab12 => "photo",
        0xcde72b806ce1004bbcc54bdc0d287cc6 => "current-inputs",
        0x14321661fac7a841bbe6817da0323144 => "program-inputs",
        0x97dffdeb793c604ca20f21869b0857f0 => "category-value",
        0x77a7111ff5d536439b5a963800153712 => "project-property",
        0xdcf1cde91791b646bd325adba41a52c2 => "property-group",
        0x274c0f42b870c2439d9df74ef1ee9b47 => "classification-system",
        0x9efc0211520dff4c98de4aa5d032bc95 => "ifc-translators",
        0xd1f9e19bd913ff45813e01c7846cd0c2 => "classification-item",
        0x7d22db11e4dbaf4588b66fddea993f71 => "params",
        0xc3ceefdbbf1b6748b8b3c4f7c859df61 => "object",
        0xaf5e42b03c166c41b030050e538b85e0 => "tread",
        0x81aed3bfc0d25f4dbadaa005458c7c3e => "riser",
        0x9db37a3173e252488ab31223970e418f => "stair-member",
        0x2c9a6ee2c3664a43974d2f92f7ff5cd5 => "stair-slab",
        0xf1312736815df449b6a196fb6801128b => "stair-plate",
        0xbe1d4f9e62936f459b2f6abb72028bbc => "marker",
        EARLIER_PART | 0x3da3fc2b38bde349bf6d52ac8b850b9f => "part",
        0xdd231e04ca9f534a96338865f82a3a40 => "master",
        0x3cafac32b8269345926cf81a205550ba => "layout",
        0x4d243b8ca4a5d645b917ce005c1c6161 => "drawref",
        0x528cbe2db393b546a0a92492c45c2ab3 => "drawing",
        0x88867cc6a39e5847be552808f8982bfa => "stored-drawing",
        0x4a793f7f092ff24aa19ff99210247ae2 => "drawing-data",
        0xae7ec0e62a5a974595a973e7543ac91e => "note",
        0x737dfebd781cca4a809b1b25747e3126 => "line",
        0x3fbb701cc400ba49bcfd07204ae33d7a => "line-marker",
        0x6ee7b99d473f6a4182d9f63a9de807e7 => "line-type",
        0x228bdcb06dadf14b97335077b6588fc4 => "border",
        0x29b6ecc7f33c9c4ca22211082672e04b => "composite",
        0x98652b46f057a541ae81739c8f487e04 => "wall-section",
        0x3151ab31ae818141a7147e4d3dd1a91d => "section-attribute",
        0x8245654faf33524eabfcc35d46765ec4 => "wall",
        0x0d9d7c5f4ba84042a67df1458abafd0e => "foot",
        0xff774432267a534da38e8f39f678c2b8 => "vertical",
        0xa061f1934e4cf74da1004fd0e8c4f1e1 => "window",
        0x8976f0d8fa9cbe4faeb40a60b8e667ee => "door",
        0x75125c944879d44187449d22d72ca486 => "floor",
        0x85ebe813335aa347a4d41e05296aec7e => "column",
        0xab821a7acd69e640a7d876564f981cf9 => "colseg",
        0x551919c4c687b64fb0745f094fe9f6a6 => "profile",
        0x3929c1d605d9e040aa57f7c8d687dc7b => "circle-profile",
        0x40ae258827f8574aa1c549d04c687c46 => "beam-section",
        0xd72bcdf4b1d4bf4ab13c59001907bbbd => "beam-section-data",
        0x85d2c2a57c5a684a95549eda9d4556ca => "beam",
        0xc67babcb3ae033419161c28ed3368672 => "beamseg",
        0x256b04bcd6271a46a6e56fa0e8594a95 => "database",
        0xcbb8a72f33eed6488daa8a3fe02bddea => "storeys",
        0xd3858d46688b6d48903456beaad7ad95 => "bounds",
        0x67acb6252b597048912d3fd0d55006c9 => "story",
        0x9561abecf585e04bbec93316bd3d3a76 => "story-visibility",
        0x7b3c36e60e94eb4daf958b3b39e86bd2 => "morph",
        0xad8c58f158255c49820bf3bcf4651007 => "body",
        0x157f0ffab429054980fac6769109847b => "stair",
        0x21764c9de9512345a3baf2121777bcbe => "roof",
        _ => return None,
    })
}

/// Most candidate links in an unaligned scan are coordinates or strings.
/// Reject absent prefixes cheaply, then check the full GUID and record kind.
struct Group {
    ids: Vec<Id>,
    prefixes: Box<[u64; 1024]>,
}

impl Default for Group {
    fn default() -> Self {
        Self { ids: Vec::new(), prefixes: Box::new([0; 1024]) }
    }
}

impl Group {
    fn push(&mut self, id: Id) {
        let prefix = (id >> 112) as usize;
        self.prefixes[prefix >> 6] |= 1u64 << (prefix & 63);
        self.ids.push(id);
    }
}

#[derive(Default)]
pub(super) struct Records {
    objects: HashMap<Id, (&'static str, Vec<u8>)>,
    groups: HashMap<&'static str, Group>,
    pub classes: std::collections::BTreeMap<Id, usize>,
    pub archive_issues: Vec<(Id, &'static str)>,
}
impl Records {
    pub fn ids(&self, kind: &str) -> &[Id] {
        self.groups.get(kind).map_or(&[], |group| group.ids.as_slice())
    }
    pub fn get(&self, id: Id) -> Data<'_> {
        Data(&self.objects[&id].1)
    }
    pub(super) fn contains_record(&self, id: Id) -> bool {
        self.objects.contains_key(&id)
    }
    pub fn is(&self, id: Id, kind: &str) -> bool {
        self.objects.get(&id).is_some_and(|r| r.0 == kind)
    }
    #[cfg(test)]
    pub(super) fn add(&mut self, id: Id, kind: &'static str, bytes: Vec<u8>) {
        self.groups.entry(kind).or_default().push(id);
        self.objects.insert(id, (kind, bytes));
    }
    /// One storey, and the id of its database, which its elements name.
    #[cfg(test)]
    pub(super) fn ground(&mut self) -> Id {
        let text = |at: usize, rest: &[u8]| {
            let mut b = vec![0; at];
            b.extend(6_u32.to_le_bytes());
            b.extend("Ground".encode_utf16().flat_map(u16::to_le_bytes));
            b.extend(rest);
            b
        };
        let [database, story, storeys] = [200, 201, 202].map(|n| Id::from_be_bytes([n; 16]));
        self.add(database, "database", text(49, &[]));
        self.add(story, "story", text(64, &database.to_be_bytes()));
        self.add(storeys, "storeys", text(62, &[0; 5]));
        database
    }
    #[cfg(test)]
    pub(super) fn replace(&mut self, id: Id, bytes: Vec<u8>) {
        if let Some(record) = self.objects.get_mut(&id) {
            record.1 = bytes;
        }
    }

    fn links<'a>(&'a self, v: Data<'a>, kind: &'a str) -> impl Iterator<Item = Id> + 'a {
        self.groups.get(kind).into_iter().flat_map(move |group| {
            v.0.windows(16).filter_map(move |s| {
                let prefix = u16::from_be_bytes([s[0], s[1]]) as usize;
                if group.prefixes[prefix >> 6] & (1u64 << (prefix & 63)) == 0 {
                    return None;
                }
                let id = Id::from_be_bytes(s.try_into().ok()?);
                (self.objects.get(&id)?.0 == kind).then_some(id)
            })
        })
    }
    pub fn many(&self, v: Data<'_>, kind: &str) -> Vec<Id> {
        // Preserve the order of the links in the owner, ignoring repeated ids.
        let mut seen = HashSet::new();
        self.links(v, kind).filter(|id| seen.insert(*id)).collect()
    }
    pub fn link(&self, v: Data<'_>, kind: &str) -> Result<Id> {
        let mut links = self.links(v, kind);
        if let Some(first) = links.next()
            && links.all(|id| id == first)
        {
            return Ok(first);
        }
        Err(format!("ambiguous or missing {kind} link"))
    }
    pub fn one(&self, v: Data<'_>, kind: &str) -> Result<Data<'_>> {
        Ok(self.get(self.link(v, kind)?))
    }
}

#[test]
fn dimension_sources_keep_the_recorded_owner_of_detached_projections() {
    // The projected drawing in these two records has different lengths.
    // The newer record has a field directory before it as well.
    let reference = 0x78346592a2a19f48b5bc670118901122_u128;
    let document = 0x15b15de369db4e4dac7f88062efde491_u128;
    let owner = 0x112233445566778899aabbccddeeff00_u128;
    let cases =
        [(130_u16, 15_usize, 0xc3ceefdbbf1b6748b8b3c4f7c859df61_u128, "object"), (131, 73, 0x75125c944879d44187449d22d72ca486, "floor")];
    for (revision, length, class, kind) in cases {
        let start = 112 + if revision == 131 { 24 } else { 0 };
        let mut bytes = vec![0; start + length + 256];
        bytes[..16].copy_from_slice(&document.to_be_bytes());
        bytes[47..49].copy_from_slice(&revision.to_le_bytes());
        bytes[49] = 3;
        bytes[53..69].copy_from_slice(&document.to_be_bytes());
        bytes[69] = 6;
        bytes[start - 8..start - 4].copy_from_slice(&[1, 0, 9, 1]);
        bytes[start - 4..start].copy_from_slice(&(length as u32).to_le_bytes());
        let at = start + length;
        bytes[at..at + 16].copy_from_slice(&class.to_be_bytes());
        bytes[at + 32..at + 48].copy_from_slice(&owner.to_be_bytes());
        element_fields("document-element", &mut bytes).unwrap();

        let mut db = Records::default();
        db.objects.insert(reference, ("document-element", bytes.clone()));
        let witness = super::native_guid(reference);
        let source = |records: &Records| super::Compatibility::source_record(super::views::missing_source(records, witness)).unwrap();
        let unresolved = serde_json::json!({"document_element":witness});
        assert_eq!(
            source(&db),
            serde_json::json!({
                "document_element":witness, "recorded_element":"44332211-6655-8877-99aa-bbccddeeff00", "recorded_type":kind
            })
        );
        // A live element, an extra component, an anonymous owner or a
        // corrupt section size must not be reported as a historical ID.
        db.objects.insert(owner, (kind, Vec::new()));
        assert_eq!(source(&db), unresolved);
        db.objects.remove(&owner);
        let at = 112 + length;
        let mut extra = bytes.clone();
        extra[at + 16] = 1;
        let mut blank = bytes.clone();
        blank[at + 32..at + 48].fill(0);
        let mut corrupt = bytes.clone();
        corrupt[108..112].copy_from_slice(&u32::MAX.to_le_bytes());
        bytes.truncate(at + 47);
        for bad in [extra, blank, corrupt, bytes] {
            db.objects.insert(reference, ("document-element", bad));
            assert_eq!(source(&db), unresolved);
        }
    }
}

#[test]
fn dimension_sources_keep_the_projection_for_a_missing_vertex_only_with_both_links() {
    let witness = 0x78346592a2a19f48b5bc670118901122_u128;
    let other = 0x8899aabbccddeeff0123456789abcdef_u128;
    let owner = 0x112233445566778899aabbccddeeff00_u128;
    let doc = 0x10111213141516171819202122232425_u128;
    let view = 0xfedcba98765432100123456789abcdef_u128;
    let relation = 0xfbc46b3834ea874280674f16b966b7af_u128;
    let slab = 0x75125c944879d44187449d22d72ca486_u128;
    let projection = 0x15b15de369db4e4dac7f88062efde491_u128;
    let mut point = vec![0; 349];
    point[204] = 1;
    point[206] = 17;
    point[210] = 135;
    point[282] = 0x12;
    point[283..299].copy_from_slice(&relation.to_be_bytes());
    point[299..315].copy_from_slice(&doc.to_be_bytes());
    for (tail, multiple, swapped) in [(166, false, false), (133, true, false), (166, true, true)] {
        let n = 640;
        let mut bytes = vec![0; n];
        bytes[..16].copy_from_slice(&projection.to_be_bytes());
        bytes[47] = 130;
        bytes[49] = 3;
        bytes[53..69].copy_from_slice(&projection.to_be_bytes());
        bytes[69] = 6;
        bytes[104..108].copy_from_slice(&[1, 0, 9, 1]);
        bytes[108] = 12;
        bytes[124..140].copy_from_slice(&slab.to_be_bytes());
        bytes[156..172].copy_from_slice(&owner.to_be_bytes());
        let end = n - tail;
        let head = end - if multiple { 53 } else { 33 };
        bytes[head - 6..head - 2].copy_from_slice(&((n - head + 2) as u32).to_le_bytes());
        bytes[head - 2] = 1;
        bytes[head] = if multiple { 1 } else { 0x11 };
        bytes[head + 1..head + 17].copy_from_slice(&relation.to_be_bytes());
        if multiple {
            bytes[head + 17] = 2;
            bytes[end - 32..end - 16].copy_from_slice(&other.to_be_bytes());
        }
        bytes[end - 16..end].copy_from_slice(&witness.to_be_bytes());
        let live = if swapped { n - 17 } else { end + 17 };
        bytes[live..live + 16].copy_from_slice(&owner.to_be_bytes());
        bytes[end + 33] = 0x12;
        bytes[end + 34..end + 50].copy_from_slice(&0xd1895284f49c9b4c9180744cbf6834f9_u128.to_be_bytes());
        bytes[end + 50..end + 66].copy_from_slice(&view.to_be_bytes());

        let mut db = Records::default();
        for (id, kind, data) in [
            (witness, "witness", point.clone()),
            (other, "witness", Vec::new()),
            (owner, "floor", Vec::new()),
            (doc, "document-element", bytes.clone()),
            (view, "document-db", Vec::new()),
        ] {
            db.groups.entry(kind).or_default().push(id);
            db.objects.insert(id, (kind, data));
        }
        let source = |records: &Records| {
            let evidence = super::views::missing_vertex(records, super::native_guid(witness), super::native_guid(owner), 17);
            super::Compatibility::source_record(evidence).unwrap()
        };
        let minimal = serde_json::json!({"element":super::native_guid(owner),"vertex":17});
        let mut detailed = minimal.clone();
        detailed["document_element"] = serde_json::json!(super::native_guid(doc));
        assert_eq!(source(&db), detailed);
        for at in [head - 6, head - 2, head, head + 1, head + 17, end - 16, live, end + 34, 156, 140] {
            db.objects.get_mut(&doc).unwrap().1[at] ^= 1;
            assert_eq!(source(&db), minimal, "bad projection at {at}");
            db.objects.get_mut(&doc).unwrap().1[at] ^= 1;
        }
        for at in [206, 210, 283, 299] {
            db.objects.get_mut(&witness).unwrap().1[at] ^= 1;
            assert_eq!(source(&db), minimal, "bad witness at {at}");
            db.objects.get_mut(&witness).unwrap().1[at] ^= 1;
        }
        db.objects.get_mut(&witness).unwrap().1.insert(0, 0);
        assert_eq!(source(&db), minimal);
        db.objects.get_mut(&witness).unwrap().1.clone_from(&point);
        if multiple {
            db.objects.get_mut(&doc).unwrap().1[end - 32..end - 16].copy_from_slice(&witness.to_be_bytes());
            assert_eq!(source(&db), minimal);
        }
    }
}

#[test]
fn library_globals_belong_to_their_working_window_and_reject_incomplete_tables() {
    use openarchistudio_core::model_options::PartDetail;
    let components = |data: &mut [u8], plan: bool| {
        let start = data.len() - 89;
        let fields = &mut data[start..];
        fields[0] = 1;
        fields[2] = if plan { 3 } else { 2 };
        fields[6] = if plan { 0 } else { 4 };
        fields[18] = 3;
        fields[20] = if plan { 1 } else { 2 };
        fields[21] = if plan { 2 } else { 1 };
        fields[22] = if plan { 5 } else { 0x23 };
        fields[26] = if plan { 0x40 } else { 1 };
        fields[55] = 1;
        fields[57] = if plan { 3 } else { 2 };
        fields[61] = if plan { 0x25 } else { 0x5a };
    };
    let mut db = Records::default();
    let key = |n| Id::from_be_bytes([n; 16]);
    let mut add = |n, kind, mut bytes: Vec<u8>, links: &[u8]| {
        bytes.extend(links.iter().flat_map(|&id| key(id).to_be_bytes()));
        db.groups.entry(kind).or_default().push(key(n));
        db.objects.insert(key(n), (kind, bytes));
    };
    add(21, "plan-database", Vec::new(), &[]);
    add(22, "story", Vec::new(), &[]);
    add(23, "view-source", Vec::new(), &[22]);
    let mut projection = vec![0; 91];
    projection[39] = 9;
    add(24, "view-projection", projection, &[]);
    for (i, plan) in [(31, true), (41, false)] {
        let mut state = vec![0; 67];
        state[39] = 3;
        if plan {
            state[51..67].copy_from_slice(&key(21).to_be_bytes());
        } else {
            state[47..49].fill(0xff);
        }
        let mut frame = vec![0; 46];
        frame[39] = 1;
        frame[44] = if plan { 1 } else { 9 };
        add(i, "window-state", state, &[i + 1, i + 2]);
        add(i + 1, "window-frame", frame, &[i]);
        let origin = if plan { vec![i, i + 3, 23] } else { vec![i, i + 3] };
        add(i + 2, "view-source", Vec::new(), &origin);
        add(i + 3, "view-options", Vec::new(), &[i + 4, 24]);
        add(i + 4, "view-model", Vec::new(), &[i + 5]);
        let mut data = vec![0; if plan { 163 } else { 162 }];
        data[47] = 3;
        if plan {
            data[39..41].copy_from_slice(&0x0410u16.to_le_bytes());
            data[45] = 130;
            data[51] = 1;
            data[53] = 1;
            data[57] = b'P';
        } else {
            data[39..41].copy_from_slice(&0x0111u16.to_le_bytes());
            data[45] = 131;
            data[52] = 1;
            data[54] = 1;
            data[58] = b'M';
        }
        components(&mut data, plan);
        data.extend(1u32.to_le_bytes());
        data.extend(0x0001_0003u32.to_le_bytes());
        data.extend(1u32.to_le_bytes());
        data.extend([b'G', 0]);
        data.extend(key(59).to_be_bytes());
        data.extend([0; 16]);
        data.extend(0x0001_0001u32.to_le_bytes());
        data.extend(16u32.to_le_bytes());
        let mut table = [0; 16];
        table[4] = i;
        data.extend(table);
        data.extend(0x0001_0001u32.to_le_bytes());
        data.extend(0u32.to_le_bytes());
        add(i + 5, "model-globals", data, &[]);
    }
    add(51, "saved-view", Vec::new(), &[52]);
    add(52, "view-source", Vec::new(), &[51, 53]);
    add(53, "view-options", Vec::new(), &[54]);
    add(54, "view-model", Vec::new(), &[55]);
    let mut snapshot = vec![0; 165];
    snapshot[39..41].copy_from_slice(&0x0410u16.to_le_bytes());
    snapshot[45] = 130;
    snapshot[47] = 3;
    snapshot[51] = 1;
    components(&mut snapshot[..161], true);
    add(55, "model-globals", snapshot.clone(), &[]);
    snapshot[57 + 14] = 1;
    add(56, "model-globals", snapshot, &[]);
    add(57, "view-model", Vec::new(), &[56]);
    add(58, "view-options", Vec::new(), &[57]);
    let progress = Progress::new();
    let (book, globals) = super::library::model_globals(&db, &progress, |_, why| panic!("{why}")).unwrap();
    assert_eq!(book.plan, Some(super::native_guid(key(36))));
    assert_eq!(book.model, Some(super::native_guid(key(46))));
    assert_eq!(book.sets.len(), 3);
    assert_eq!(book.sets[&book.plan.unwrap()].name, "P");
    assert_eq!(book.sets[&book.model.unwrap()].name, "M");
    let plan = book.plan_parts(None);
    let model = book.model_parts(None);
    let raw = super::library::unmapped_view_settings(&db, &book);
    assert_eq!(raw.len(), 3);
    for (key, version, len) in [(book.plan.unwrap(), 130, 15), (book.model.unwrap(), 131, 13)] {
        let entry = &raw[&key.to_string()];
        assert_eq!(entry["revision"], version);
        assert_eq!(entry["prefix"].as_array().unwrap().len(), len);
        assert_eq!(entry["components"].as_array().unwrap().len(), 89);
        assert_eq!(entry["components"][26], if version == 130 { 0x40 } else { 1 });
    }
    assert_eq!((plan.curtain.frames, plan.curtain.panels), (PartDetail::Simplified, PartDetail::Hidden));
    assert_eq!((model.curtain.frames, model.curtain.panels), (PartDetail::Schematic, PartDetail::Full));
    assert!(plan.stair.ceiling && !plan.stair.schematic && plan.stair.path && !plan.stair.numbers);
    assert!(!model.stair.ceiling && model.stair.schematic && model.stair.path && model.stair.numbers);
    assert!(plan.stair.direction_text && !plan.stair.supports && !plan.stair.reflected_path && plan.stair.reflected_supports);
    assert!(!model.stair.direction_text && model.stair.supports && model.stair.reflected_path && !model.stair.reflected_supports);
    assert!(plan.stair.reflected_support_symbols.stringers && !plan.stair.reflected_support_symbols.carriage);
    assert!(model.stair.support_symbols.carriage && !model.stair.support_symbols.stringers);
    assert_eq!((plan.railing.detail, model.railing.detail), (PartDetail::Schematic, PartDetail::Simplified));
    assert!(plan.railing.posts && !plan.railing.inner_posts && plan.railing.balusters && !plan.railing.panels);
    assert!(!plan.railing.top_rail && plan.railing.handrails && !plan.railing.rails);
    assert!(!model.railing.posts && model.railing.inner_posts && !model.railing.balusters && model.railing.panels);
    assert!(model.railing.top_rail && !model.railing.handrails && model.railing.rails);
    assert!(super::library::combination_id(&db, db.get(key(58))).is_none());
    let saved = super::library::combination_id(&db, db.get(key(53))).unwrap();
    assert!(book.sets[&super::native_guid(saved)].name.is_empty());
    assert_eq!(book.model_parts(Some(super::native_guid(saved))), plan);
    assert_eq!(globals.iter().filter(|g| g.plan || g.model).count(), 2);
    for g in globals.iter().filter(|g| g.plan || g.model) {
        assert!(g.library.revision.is_empty());
        assert_ne!(g.plan, g.model);
        let expected = if g.plan { 31 } else { 41 };
        assert_eq!((g.id, g.table[4]), (key(expected + 5), expected));
    }
    // Unknown stair data must not replace the rest of the saved view
    // with the active combination or discard its library settings.
    let table_count = globals.len();
    let stair_version = 161 - 89 + 18;
    db.objects.get_mut(&key(55)).unwrap().1[161 - 89 + 2] = 1;
    db.objects.get_mut(&key(55)).unwrap().1[stair_version] = 9;
    let mut issues = Vec::new();
    let (other, tables) = super::library::model_globals(&db, &progress, |id, why| issues.push((id, why.to_owned()))).unwrap();
    assert_eq!(issues, [(saved, "unsupported stair component settings".to_owned())]);
    let recovered = other.model_parts(Some(super::native_guid(saved)));
    assert_eq!(recovered.stair, Default::default());
    assert_eq!(recovered.curtain.frames, PartDetail::Axis);
    assert_eq!(recovered.curtain.panels, plan.curtain.panels);
    assert_eq!(recovered.railing, plan.railing);
    assert_eq!(tables.len(), table_count);
    db.objects.get_mut(&key(55)).unwrap().1[stair_version] = 3;
    db.objects.get_mut(&key(46)).unwrap().1.pop();
    let mut errors = Vec::new();
    let (book, globals) = super::library::model_globals(&db, &progress, |id, _| errors.push(id)).unwrap();
    assert_eq!(book.model, Some(super::native_guid(key(46))));
    assert_eq!(book.model_parts(None), model);
    assert_eq!(book.plan_parts(None), plan);
    assert_eq!(errors, [key(46)]);
    assert_eq!(globals.iter().filter(|g| g.plan).count(), 1);
    assert!(!globals.iter().any(|g| g.model));
    db.objects.get_mut(&key(46)).unwrap().1.truncate(161);
    let (book, _) = super::library::model_globals(&db, &progress, |_, _| {}).unwrap();
    assert!(book.model.is_none(), "an incomplete header cannot identify a valid set");
    db.objects.get_mut(&key(32)).unwrap().1[44] = 9;
    assert!(!super::library::model_globals(&db, &progress, |_, _| {}).unwrap().1.iter().any(|g| g.plan || g.model));
}

#[test]
fn working_layer_switches_follow_the_complete_model_window_and_reject_ambiguous_states() {
    let mut db = Records::default();
    let key = |n| Id::from_be_bytes([n; 16]);
    let mut add = |n, kind, mut bytes: Vec<u8>, links: &[u8]| {
        bytes.extend(links.iter().flat_map(|&id| key(id).to_be_bytes()));
        db.groups.entry(kind).or_default().push(key(n));
        db.objects.insert(key(n), (kind, bytes));
    };
    let text = |offset, value: &str| {
        let mut bytes = vec![0; offset];
        bytes.extend((value.encode_utf16().count() as u32).to_le_bytes());
        bytes.extend(value.encode_utf16().flat_map(u16::to_le_bytes));
        bytes
    };
    add(1, "database", text(49, "Ground"), &[]);
    add(2, "story", text(64, "Ground"), &[1]);
    add(3, "storeys", text(62, "Ground"), &[]);
    for (id, name, hidden) in [(7, "Frame", 1), (8, "Notes", 0)] {
        let mut v = text(55, name);
        v.extend([0; 39]);
        v[71] = id;
        v[75] = hidden;
        v[104] = 4;
        add(id, "layer", v, &[]);
    }
    let mut state = vec![0; 67];
    state[39] = 2;
    state[47..49].copy_from_slice(&0xffff_u16.to_le_bytes());
    add(10, "window-state", state, &[11, 12]);
    let mut frame = vec![0; 46];
    frame[39] = 1;
    frame[44] = 9;
    add(11, "window-frame", frame, &[10]);
    add(12, "view-source", Vec::new(), &[10, 13]);
    add(13, "view-options", Vec::new(), &[12, 14, 15]);
    let mut projection = vec![0; 91];
    projection[39] = 8;
    projection[90] = 1;
    projection[41] = 130;
    projection[43] = 3;
    projection.extend(1u16.to_le_bytes());
    projection.extend(text(0, "Свет"));
    projection.extend(1u16.to_le_bytes());
    projection.extend(text(0, "Print"));
    projection.extend([0; 62]);
    add(14, "view-projection", projection, &[13]);
    let mut style = text(51, "Свет");
    style[39] = 1;
    style[41] = 130;
    style[43] = 3;
    style.extend([0; 34]);
    add(17, "projection-style", style, &[]);
    add(15, "view-layers", text(53, ""), &[13, 16]);
    let mut layers = vec![0; 132];
    layers[100] = 2;
    layers[106] = 7;
    layers[111] = 1;
    layers[112] = 1;
    layers[113] = 6;
    layers[119] = 8;
    layers[123] = 1;
    layers[126] = 1;
    add(16, "layer-combination", layers, &[15]);

    let switches = |db: &Records| {
        let progress = Progress::new();
        let mut project = super::Project::new(db, &progress).unwrap();
        let (_, current) = project.project_layers().unwrap();
        let m = project.session.model_mut();
        let edges = super::layers::model_window_edges(db);
        super::layers::working_view(m, current, &[], edges, None).unwrap();
        assert!(
            matches!(m.elements.get(m.default_3d().unwrap()), Some(openarchistudio_core::model::Element::View3D(view)) if view.display.edges == edges.unwrap_or(true))
        );
        m.layer_state(m.default_3d().unwrap()).unwrap().clone()
    };
    assert_eq!(super::layers::model_window_edges(&db), Some(false));
    for (id, offset, byte) in [(17, 96, 2), (17, 55, 0), (14, 43, 9), (14, 107, 0xff), (11, 44, 1)] {
        let old = std::mem::replace(&mut db.objects.get_mut(&key(id)).unwrap().1[offset], byte);
        assert_eq!(super::layers::model_window_edges(&db), None);
        db.objects.get_mut(&key(id)).unwrap().1[offset] = old;
    }
    let model = switches(&db);
    assert_eq!(model.hidden, [20].into());
    assert_eq!(model.locked, [19].into());
    assert_eq!(model.wireframe, [19].into());
    assert_eq!(model.intersection_group(19), 6);
    // The active plan hides the opposite layer. It is the fallback
    // for other window kinds, repeated layer keys and malformed bytes.
    for (id, at, value) in [(11, 44, 1), (16, 119, 7), (16, 123, 2), (16, 100, 1)] {
        let old = std::mem::replace(&mut db.objects.get_mut(&key(id)).unwrap().1[at], value);
        let plan = switches(&db);
        assert_eq!(plan.hidden, [19].into());
        assert_eq!(plan.intersection_group(19), 4);
        db.objects.get_mut(&key(id)).unwrap().1[at] = old;
    }
}

#[test]
fn saved_camera_and_axonometry_share_a_source_class_but_keep_their_own_projection() {
    use openarchistudio_core::model::Element;

    let mut db = Records::default();
    let key = |n| Id::from_be_bytes([n; 16]);
    let mut add = |n, kind, mut bytes: Vec<u8>, links: &[u8]| {
        bytes.extend(links.iter().flat_map(|&id| key(id).to_be_bytes()));
        db.groups.entry(kind).or_default().push(key(n));
        db.objects.insert(key(n), (kind, bytes));
    };
    let text = |offset, value: &str| {
        let mut bytes = vec![0; offset];
        bytes.extend((value.encode_utf16().count() as u32).to_le_bytes());
        bytes.extend(value.encode_utf16().flat_map(u16::to_le_bytes));
        bytes
    };
    add(1, "database", text(49, "Ground"), &[]);
    add(2, "story", text(64, "Ground"), &[1]);
    add(3, "storeys", text(62, "Ground"), &[]);
    let mut scale = vec![0; 51];
    scale[47] = 100;
    add(4, "view-scale", scale, &[]);
    let mut filter = text(64, "Retained fabric");
    filter.extend([3, 0, 0, 0, 0, 2, 2, 3, 0, 0, 0]);
    for _ in 0..3 {
        filter.extend(2_u64.to_le_bytes());
    }
    add(5, "renovation-filter", filter, &[]);
    add(6, "view-renovation", text(53, "Former label"), &[5]);
    add(7, "view-renovation", text(53, "Retained fabric"), &[]);
    for (i, perspective) in [(20, true), (40, false)] {
        let mut base = vec![0; 57];
        base[56] = u8::from(!perspective);
        add(i, "projection-3d", base, &[]);
        let mut settings = vec![0; 206];
        settings[39] = 8;
        settings[41] = 130;
        settings[43] = 3;
        settings[90] = u8::from(perspective);
        let mut put = |at, number: f64| settings[at..at + 8].copy_from_slice(&number.to_le_bytes());
        put(51, 123.);
        put(59, 34.);
        for (j, value) in [3., -1., 2.1, 1.6, -1., 0.7, 90., 0.].into_iter().enumerate() {
            put(91 + j * 8, value);
        }
        put(158, 1.);
        put(190, 1.);
        put(198, -90.);
        add(i + 1, "view-projection", settings, &[]);
        add(i + 2, "view-options", Vec::new(), &[4, i + 1, if perspective { 6 } else { 7 }]);
        add(i + 3, "view-source", Vec::new(), &[i, i + 2]);
        add(i + 4, "saved-view", text(63, if perspective { "" } else { "Perspective" }), &[i + 3]);
    }
    let progress = Progress::new();
    let mut project = super::Project::new(&db, &progress).unwrap();
    project.saved_views().unwrap();
    project.graphic_attributes().unwrap();
    let model = &project.session.model;
    assert_eq!(model.browser.sources.iter().map(|s| s.kind.as_str()).collect::<Vec<_>>(), ["perspective", "axonometry"]);
    let view = |i| {
        let Some(Element::View3D(v)) = model.elements.get(super::native_guid(key(i))) else { panic!("missing projection") };
        v
    };
    let v = view(24);
    assert_eq!(v.name, "Perspective");
    let camera = v.camera.unwrap();
    assert_eq!(camera.eye, [3000., -1000., 2100.]);
    assert_eq!(camera.target, [1600., -1000., 700.]);
    assert!((v.lens().unwrap() - 18.).abs() < 1e-9);
    assert!((v.elevation - 45.).abs() < 1e-9);
    assert_eq!((v.graphics.sun.azimuth, v.graphics.sun.altitude), (123., 34.));
    assert_eq!(v.graphics.scale, Some(100.));
    let other = view(44);
    for camera in [v, other] {
        assert_eq!(camera.graphics.phase_filter.as_deref(), Some("Retained fabric"));
    }
    assert_ne!(other.name, v.name);
    assert!(other.camera.is_none() && other.lens().is_none());
    assert!(other.document.is_none() && v.document.is_none());
}

#[test]
fn saved_sections_use_the_depth_line_and_split_stepped_sheet_frames() {
    use openarchistudio_core::{
        geom::P2,
        model::{Element, Sheet},
    };

    let mut db = Records::default();
    let key = |n| Id::from_be_bytes([n; 16]);
    let mut add = |n, kind, mut bytes: Vec<u8>, links: &[u8]| {
        bytes.extend(links.iter().flat_map(|&id| key(id).to_be_bytes()));
        db.groups.entry(kind).or_default().push(key(n));
        db.objects.insert(key(n), (kind, bytes));
    };
    let text = |offset, value: &str| {
        let mut bytes = vec![0; offset];
        bytes.extend((value.encode_utf16().count() as u32).to_le_bytes());
        bytes.extend(value.encode_utf16().flat_map(u16::to_le_bytes));
        bytes
    };
    let number = |bytes: &mut [u8], at: usize, n: f64| bytes[at..at + 8].copy_from_slice(&n.to_le_bytes());
    add(1, "database", text(49, "Ground"), &[]);
    add(2, "story", text(64, "Ground"), &[1]);
    add(3, "storeys", text(62, "Ground"), &[]);
    let mut scale = vec![0; 51];
    scale[47] = 100;
    add(4, "view-scale", scale, &[]);
    add(5, "view-layers", text(53, "Cuts"), &[]);
    let mut layers = text(59, "Cuts");
    layers.extend([0; 43]);
    layers[73] = 20;
    add(6, "layer-combination", layers, &[]);
    add(7, "view-options", Vec::new(), &[4, 5]);
    for (i, stepped) in [(20, false), (40, true)] {
        let mut plane = vec![0; 250];
        for at in [108, 118, 124, 130, 140] {
            plane[at] = 1;
        }
        number(&mut plane, 155, 4.);
        number(&mut plane, 163, -1.);
        let mut line = |values: &[f64]| {
            plane.extend(1u16.to_le_bytes());
            plane.extend((values.len() as u32 / 2).to_le_bytes());
            plane.extend(values.iter().flat_map(|v| v.to_le_bytes()));
        };
        if stepped {
            line(&[4., -2., 7., -2., 7., -1., 9., -1.]);
            line(&[4., 0., 9., 0.]);
            line(&[4., 3., 9., 3.]);
        } else {
            line(&[9., -2., 4., -2.]);
            line(&[9., 0., 4., 0.]);
            line(&[9., 3., 4., 3.]);
        }
        add(i, "section", Vec::new(), &[]);
        add(i + 1, "interior-plane", plane, &[i]);
        add(i + 2, "section-db", text(69, "B"), &[i + 1]);
        add(i + 3, "section-source", Vec::new(), &[i + 2]);
        add(i + 4, "view-source", Vec::new(), &[i + 3, 7]);
        add(i + 5, "saved-view", text(63, "Workshop"), &[i + 4]);
    }

    // Two signed elevations in one record and a separate horizontal span.
    // In both cases the x values are stations from the project origin.
    let mut elevations = vec![0; 349];
    elevations[157] = 3;
    elevations[214] = 7;
    add(70, "dimension", elevations, &[71, 72, 42]);
    add(75, "dimension", vec![0; 349], &[76, 77, 22]);
    for (id, chain, x, z, value) in [(71, 70, 8., -0.5, -0.5), (72, 70, 8., 1.25, 1.25), (76, 75, 5., 1.5, 0.), (77, 75, 8., 1.5, 3.)] {
        let mut witness = vec![0; 272];
        witness[163] = 7;
        witness[165] = 1;
        add(id, "witness", witness, &[chain, id + 2]);
        let mut position = vec![0; 159];
        for (at, v) in [(71, x), (79, z), (87, x), (95, z), (151, value)] {
            number(&mut position, at, v);
        }
        add(id + 2, "witness-position", position, &[]);
    }

    // At double magnification the drawing at 1:100 occupies 120 mm for
    // 6 m, from station 3.5 m to 9.5 m. The step is at station 7 m.
    let mut drawing = vec![0; 596];
    for at in [177, 289] {
        drawing[at] = 5;
    }
    drawing[295] = 6;
    for at in [185, 416, 464, 500, 506, 512, 522] {
        drawing[at] = 1;
    }
    for (at, v) in [(120, 0.01), (128, 0.08), (145, 0.08), (153, 0.06), (161, 0.2), (169, 0.18), (432, 2.), (588, 0.01)] {
        number(&mut drawing, at, v);
    }
    add(60, "drawing-source", vec![0; 50], &[45]);
    add(61, "linked-drawing", Vec::new(), &[60]);
    add(62, "drawing", drawing, &[61]);
    add(63, "drawref", Vec::new(), &[62]);
    let progress = Progress::new();
    let mut project = super::Project::new(&db, &progress).unwrap();
    project.saved_views().unwrap();
    let owners = project.dimension_sources().unwrap();
    project.document_dimensions(owners).unwrap();
    let sheet = Sheet { name: "Study".into(), number: "01".into(), size: "A3".into(), ..Sheet::default() };
    project.add_paper_element(key(64), Element::Sheet(sheet)).unwrap();
    assert!(project.linked_drawing(key(64), key(63)).unwrap());
    project.project_layers().unwrap();
    let guid = |id| super::native_guid(key(id));
    let m = &project.session.model;
    let straight = m.section(guid(25)).unwrap();
    assert_eq!((straight.start, straight.end), (P2(4000., -2000.), P2(9000., -2000.)));
    assert_eq!((straight.depth, straight.crop), (Some(5000.), Some([-1000., 4000.])));
    assert!(!project.section_steps.contains_key(&guid(25)));
    let other = project.section_steps[&guid(45)][0];
    for (id, z) in [(71, -500.), (72, 1250.)] {
        let Some(Element::Spot(spot)) = m.elements.get(guid(id)) else { panic!("missing spot") };
        assert_eq!((spot.at, spot.view, spot.host), (P2(4000., z), guid(45), None));
        assert_eq!(m.spot_value(spot), Some(z));
        let p = spot.projection.as_ref().unwrap();
        assert_eq!(p.source, guid(70));
        assert_eq!(p.reference, Some(openarchistudio_core::model::DimensionWitnessSource::Independent));
    }
    let Some(Element::Dimension3D(span)) = m.elements.get(guid(77)) else { panic!("missing section span") };
    assert_eq!(span.view, guid(25));
    assert_eq!(span.refs[0].at, [5000., -2000., 1500.]);
    assert_eq!(span.refs[1].at, [8000., -2000., 1500.]);
    assert!(m.browser.sources.iter().any(|s| s.id == other && s.source == guid(40)));
    assert_eq!(m.section(other).unwrap().depth, Some(4000.));
    assert!(m.section(other).unwrap().number.is_none());
    let codes: Vec<_> = [guid(25), guid(45)].into_iter().filter_map(|id| m.section(id)?.number.as_deref()).collect();
    assert_eq!(codes, ["B"]);
    for id in [guid(25), guid(45), other] {
        let g = &m.section(id).unwrap().graphics;
        assert_eq!((g.scale, g.layer_combination), (Some(100.), 25));
    }
    let source = m.browser.sources.iter().find(|s| s.id == guid(45)).unwrap();
    assert_eq!(source.source, guid(40));
    assert_eq!(source.placements[0].frame, [P2(80., 60.), P2(200., 180.)]);
    let Some(Element::Viewport(first)) = m.elements.get(guid(62)) else { panic!("missing section drawing") };
    assert_eq!((first.view, first.at, first.scale), (guid(45), P2(115., 120.), 50.));
    assert_eq!(first.crop, Some([P2(-500., -1000.), P2(3000., 5000.)]));
    let next = m
        .elements
        .values()
        .find_map(|e| match e {
            Element::Viewport(v) if v.view == other => Some(v),
            _ => None,
        })
        .unwrap();
    assert_eq!((next.at, next.scale), (P2(175., 120.), 50.));
    assert_eq!(next.crop, Some([P2(0., -1000.), P2(2500., 5000.)]));
}

#[test]
fn a_storey_placed_by_name_on_several_sheets_keeps_each_frame() {
    use openarchistudio_core::{
        geom::P2,
        model::{Element, Sheet},
    };

    let mut db = Records::default();
    let key = |n| Id::from_be_bytes([n; 16]);
    let mut add = |n, kind, mut bytes: Vec<u8>, links: &[u8]| {
        bytes.extend(links.iter().flat_map(|&id| key(id).to_be_bytes()));
        db.groups.entry(kind).or_default().push(key(n));
        db.objects.insert(key(n), (kind, bytes));
    };
    let text = |offset, value: &str| {
        let mut bytes = vec![0; offset];
        bytes.extend((value.encode_utf16().count() as u32).to_le_bytes());
        bytes.extend(value.encode_utf16().flat_map(u16::to_le_bytes));
        bytes
    };
    add(1, "database", text(49, "Ground"), &[]);
    add(2, "story", text(64, "Ground"), &[1]);
    add(3, "storeys", text(62, "Ground"), &[]);
    // 120 by 80 mm of paper at 1:100. The project origin is at (100, 80) mm.
    let mut drawing = vec![0; 205];
    for (at, v) in [(120, 0.1), (128, 0.08), (145, 0.08), (153, 0.06), (161, 0.2), (169, 0.14)] {
        drawing[at..at + 8].copy_from_slice(&f64::to_le_bytes(v));
    }
    drawing[177] = 5;
    drawing[185] = 1;
    for v in [0.08, 0.06, 0.08, 0.14, 0.2, 0.14, 0.2, 0.06, 0.08, 0.06] {
        drawing.extend(f64::to_le_bytes(v));
    }
    let mut unreadable = drawing.clone();
    unreadable[181] = 4;
    for (n, bytes) in [(10, drawing.clone()), (12, drawing), (14, unreadable)] {
        add(n, "drawing", bytes, &[]);
        add(n + 1, "drawref", Vec::new(), &[n]);
    }
    let progress = Progress::new();
    let mut project = super::Project::new(&db, &progress).unwrap();
    for (n, number) in [(20, "01"), (21, "02"), (22, "03")] {
        let sheet = Sheet { name: "Study".into(), number: number.into(), size: "A3".into(), ..Sheet::default() };
        project.add_paper_element(key(n), Element::Sheet(sheet)).unwrap();
    }
    project.place_named(key(20), key(11), "Ground", [100., 80.], 100).unwrap();
    let repeated = project.place_named(key(21), key(13), "Ground", [100., 80.], 100);
    // A frame that cannot be read costs this drawing alone, never the project.
    let lost = project.place_named(key(22), key(15), "Ground", [100., 80.], 100);
    let m = &project.session.model;
    m.check().unwrap();
    repeated.unwrap();
    assert!(lost.unwrap_err().contains("drawing arcs"));
    let placed = |n| {
        let sheet = super::native_guid(key(n));
        m.elements
            .values()
            .filter_map(|e| match e {
                Element::Viewport(v) if v.sheet == sheet => Some(v),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let (first, second) = (placed(20), placed(21));
    assert_eq!((first.len(), second.len(), placed(22).len()), (1, 1, 0));
    assert_eq!((first[0].at, first[0].crop), (P2(100., 80.), None));
    assert_eq!((second[0].view, second[0].at, second[0].scale), (first[0].view, P2(140., 100.), 100.));
    let [a, b] = second[0].crop.unwrap();
    assert!((a - P2(-2000., -2000.)).length() < 0.001 && (b - P2(10000., 6000.)).length() < 0.001, "{a:?} {b:?}");
}

#[test]
fn a_repeated_storey_whose_drawing_was_never_updated_shows_whole() {
    use openarchistudio_core::{
        geom::P2,
        model::{Element, Sheet},
    };

    let mut db = Records::default();
    let key = |n| Id::from_be_bytes([n; 16]);
    let mut add = |n, kind, mut bytes: Vec<u8>, links: &[u8]| {
        bytes.extend(links.iter().flat_map(|&id| key(id).to_be_bytes()));
        db.groups.entry(kind).or_default().push(key(n));
        db.objects.insert(key(n), (kind, bytes));
    };
    let text = |offset, value: &str| {
        let mut bytes = vec![0; offset];
        bytes.extend((value.encode_utf16().count() as u32).to_le_bytes());
        bytes.extend(value.encode_utf16().flat_map(u16::to_le_bytes));
        bytes
    };
    add(1, "database", text(49, "Ground"), &[]);
    add(2, "story", text(64, "Ground"), &[1]);
    add(3, "storeys", text(62, "Ground"), &[]);
    // Two inches square round the project origin, which is at (200, 150) mm.
    let drawing = |cropped: bool| {
        let mut bytes = vec![0; 205];
        let [x, y, a, b] = [0.2 - 0.0254, 0.15 - 0.0254, 0.2 + 0.0254, 0.15 + 0.0254];
        for (at, v) in [(120, 0.2), (128, 0.15), (145, x), (153, y), (161, a), (169, b)] {
            bytes[at..at + 8].copy_from_slice(&f64::to_le_bytes(v));
        }
        bytes[177] = 5;
        bytes[185] = 1;
        for v in [x, y, x, b, a, b, a, y, x, y] {
            bytes.extend(f64::to_le_bytes(v));
        }
        let end = bytes.len();
        bytes.resize(end + 91 + 8 * 5, 0);
        bytes[end + 4] = 5;
        bytes[end + 10] = 6;
        // An empty title, then the magnification, the angle and whether the user cropped it.
        bytes.extend([1, 0, 0, 0, 0, 0]);
        bytes.resize(bytes.len() + 10, 0);
        let at = bytes.len();
        bytes.extend(1f64.to_le_bytes());
        bytes.resize(at + 64, 0);
        bytes[at + 29] = u8::from(cropped);
        bytes
    };
    for (n, cropped) in [(10, false), (12, false), (14, true)] {
        add(n, "drawing", drawing(cropped), &[]);
        add(n + 1, "drawref", Vec::new(), &[n]);
    }
    let progress = Progress::new();
    let mut project = super::Project::new(&db, &progress).unwrap();
    for (n, number) in [(20, "01"), (21, "02"), (22, "03")] {
        let sheet = Sheet { name: "Study".into(), number: number.into(), size: "A3".into(), ..Sheet::default() };
        project.add_paper_element(key(n), Element::Sheet(sheet)).unwrap();
    }
    project.session.execute("wall", &serde_json::json!({"points": [[2000, 1000], [12000, 1000], [12000, 7000]]})).unwrap();
    for (sheet, drawref) in [(20, 11), (21, 13), (22, 15)] {
        project.place_named(key(sheet), key(drawref), "Ground", [200., 150.], 100).unwrap();
    }
    let m = &project.session.model;
    m.check().unwrap();
    let placed = |n| {
        let sheet = super::native_guid(key(n));
        m.elements.values().find_map(|e| match e {
            Element::Viewport(v) if v.sheet == sheet => Some(v),
            _ => None,
        })
    };
    let v = placed(21).unwrap();
    let [a, b] = v.crop.unwrap();
    assert!(a.0 < 2000. && a.1 < 1000. && b.0 > 12000. && b.1 > 7000., "{a:?} {b:?}");
    // It stands where the first placement, which has no frame, does.
    let first = placed(20).unwrap();
    assert_eq!((first.crop, first.at, v.at), (None, P2(200., 150.), P2(200., 150.)));
    // A frame of that size which the user cropped is the user's.
    let [a, b] = placed(22).unwrap().crop.unwrap();
    assert!((a - P2(-2540., -2540.)).length() < 0.001 && (b - P2(2540., 2540.)).length() < 0.001, "{a:?} {b:?}");
}

#[test]
fn composite_wall_links_its_top_and_passes_the_same_section_to_the_door() {
    let mut db = Records::default();
    let key = |n| Id::from_be_bytes([n; 16]);
    let mut add = |n, kind, mut bytes: Vec<u8>, links: &[u8]| {
        bytes.extend(links.iter().flat_map(|&id| key(id).to_be_bytes()));
        db.groups.entry(kind).or_default().push(key(n));
        db.objects.insert(key(n), (kind, bytes));
    };
    let text = |offset, value: &str| {
        let mut bytes = vec![0; offset];
        bytes.extend((value.encode_utf16().count() as u32).to_le_bytes());
        bytes.extend(value.encode_utf16().flat_map(u16::to_le_bytes));
        bytes
    };
    let number = |bytes: &mut [u8], at: usize, n: f64| bytes[at..at + 8].copy_from_slice(&n.to_le_bytes());
    add(1, "database", text(49, "Ground"), &[]);
    add(2, "story", text(64, "Ground"), &[1]);
    add(3, "database", text(49, "Mezzanine"), &[]);
    let mut upper = text(64, "Mezzanine");
    upper[60] = 1;
    add(4, "story", upper, &[3]);
    let mut storeys = text(62, "Ground");
    storeys.extend([0; 5]);
    storeys.extend(3.2_f64.to_le_bytes());
    storeys.extend(text(2, "Mezzanine"));
    add(5, "storeys", storeys, &[]);

    let mut composite = text(55, "Workshop envelope");
    let at = composite.len();
    composite.resize(at + 45 + 3 * 23, 0);
    composite[at] = 1;
    composite[at + 2] = 11;
    composite[at + 6] = 4;
    number(&mut composite, at + 35, 0.275);
    composite[at + 43] = 3;
    for (i, (material, function, thickness)) in [(21, 5, 0.025), (22, 6, 0.075), (23, 1, 0.175)].into_iter().enumerate() {
        let pos = at + 45 + 23 * i;
        composite[pos..pos + 8].copy_from_slice(&[5, 1, 17, 0, 0, 0, 1, 0]);
        composite[pos + 8] = material;
        composite[pos + 14] = function;
        number(&mut composite, pos + 15, thickness);
    }
    add(6, "composite", composite, &[]);
    // Two bounded cuts on the stored axis, one referenced twice. The
    // native wall runs in the opposite direction and retains its storey.
    for (id, a, d, x0, x1, nx) in [(12, -0.6, 1.2, 0., 2., 1.), (13, 0.6, 3.6, -5., -2., -1.)] {
        let mut plane = vec![0; 264];
        plane[63..71].copy_from_slice(&[3, 0, 2, 0, 2, 0, 1, 0]);
        for (i, n) in [a, 0., 0.8, d, x0, x1, nx, 0.].into_iter().enumerate() {
            number(&mut plane, 71 + 8 * i, n);
        }
        plane[137] = 1;
        plane[247..263].copy_from_slice(&key(7).to_be_bytes());
        add(id, "wall-gable", plane, &[]);
    }
    let at = 126 + 3 * 22;
    let mut wall = vec![0; at + 290];
    let mut link = |pos: usize| {
        wall[pos] = 1;
        wall[pos + 4] = 6;
        wall[pos + 6..pos + 22].copy_from_slice(&key(12).to_be_bytes());
        wall[pos + 22] = 1;
    };
    link(116);
    link(at + 240);
    wall[116] = 3;
    for (i, id) in [(142, 13), (164, 12)] {
        wall[i] = 6;
        wall[i + 2..i + 18].copy_from_slice(&key(id).to_be_bytes());
        wall[i + 18] = id - 11;
    }
    wall[114] = 1;
    wall[186] = 1;
    number(&mut wall, at + 16, 5.);
    wall[at + 40] = 1;
    number(&mut wall, at + 77, 0.275);
    number(&mut wall, at + 85, 0.275);
    number(&mut wall, at + 93, -0.035);
    number(&mut wall, at + 145, -0.05);
    number(&mut wall, at + 161, 0.1);
    wall[at + 209] = 2;
    wall[at + 225] = 2;
    wall[at + 229] = 11;
    wall[at + 245 + 22] = 3;
    add(7, "wall", wall, &[1]);
    add(8, "door", vec![0; 320], &[7]);
    add(9, "part", Vec::new(), &[]);
    let progress = Progress::new();
    let mut project = super::Project::new(&db, &progress).unwrap();
    for i in [21, 22, 23] {
        let name = format!("Skin {i}");
        project.plain_material(i, i, &name);
        assert_eq!(project.building_names[&i], name);
        assert_eq!(project.session.model.materials[&name].surface_index, None);
        project.materials.insert(i, i);
    }
    project.element("wall", key(7), db.get(key(7)), 0).unwrap();
    project.wall_trims().unwrap();
    let model = &project.session.model;
    let guid = super::native_guid(key(7));
    let wall = model.wall(guid).unwrap();
    assert_eq!(wall.profile.len(), 1);
    assert_eq!(wall.profile[0].len(), 5);
    let top = |x| openarchistudio_core::walls::profile::top_at(wall, x).map(f64::round);
    assert_eq!([top(0.), top(3000.), top(5000.)], [Some(750.), Some(3000.), Some(1500.)]);
    assert_eq!(wall.top_level, Some(super::native_guid(key(4))));
    assert_eq!((wall.base_offset, wall.top_offset, wall.height), (100., -50., 3050.));
    assert_eq!(wall.location.name(), "exterior-core");
    let layers = &model.types.wall[&wall.type_name].layers;
    assert_eq!(layers.iter().map(|l| l.thickness).collect::<Vec<_>>(), [25., 75., 175.]);
    assert_eq!(layers[2].material, "Skin 23");
    assert_eq!(wall.reference_offset, -35.);
    assert_eq!(openarchistudio_core::walls::faces(model, wall), (65., -210.));
    let mut hosts = super::library::HostIndex::read(&db, &|| false).unwrap();
    let context = hosts.placed(&db, key(8), key(9), "door");
    assert_eq!(context["wall_thickness_mm"], 275.);
    assert_eq!(context["wall_height_mm"], 3050.);
    let edit = serde_json::json!({"id":guid,"profile":[[[0,0],[5000,0],[5000,1500],[3000,2700],[0,750]]]});
    project.session.execute("modify", &edit).unwrap();
    let edited = project.session.model.wall(guid).unwrap();
    assert_eq!(openarchistudio_core::walls::profile::top_at(edited, 3000.), Some(2700.));
    assert_eq!((edited.height, edited.top_level), (3050., Some(super::native_guid(key(4)))));
}

#[test]
fn earlier_parts_read_short_tables_without_claiming_a_library_revision() {
    let mut db = Records::default();
    let inputs = Id::from_be_bytes([12; 16]);
    let mut part = EARLIER_PART.to_be_bytes().to_vec();
    part.extend([9; 80]);
    assert_eq!(role(EARLIER_PART), Some("part"));
    db.objects.insert(1, ("part", part));
    db.objects.insert(2, ("door", inputs.to_be_bytes().to_vec()));
    db.groups.entry("current-inputs").or_default().push(inputs);
    let mut table = vec![0; 54 + 16 + 72];
    table[41] = 2;
    table[43] = 3;
    table[50] = 1;
    table[54] = 1;
    table[70] = 2;
    table[94] = b'A';
    table[86..94].copy_from_slice(&0.85_f64.to_le_bytes());
    db.objects.insert(inputs, ("current-inputs", table));
    assert_eq!(super::library::main_guid(db.get(1)), None);
    assert_eq!(super::Params::placed(&db, 2, 1, "door").unwrap().get("a"), 850.);
    assert!(!super::Params::load(&db, 1, "door").unwrap().has("a"));
    db.objects.get_mut(&inputs).unwrap().1[50] = 2;
    assert!(super::Params::table(&db, 2).is_none());
}

#[test]
fn wide_openings_share_the_library_dimensions_and_reveal() {
    let mut db = Records::default();
    let mut storeys = vec![0; 52];
    storeys[50..52].copy_from_slice(&257u16.to_le_bytes());
    let mut story = vec![0; 55];
    story[49] = 7;
    story[53] = 130;
    let mut door = vec![0; 360];
    door[57] = 130;
    door[59] = 3;
    door[137..145].copy_from_slice(&1.25_f64.to_le_bytes());
    door[145..153].copy_from_slice(&2.25_f64.to_le_bytes());
    door[221] = 3;
    door[303..311].copy_from_slice(&0.125_f64.to_le_bytes());
    for (id, kind, bytes) in [(1, "storeys", storeys), (2, "story", story), (3, "door", door), (4, "part", Vec::new())] {
        db.groups.entry(kind).or_default().push(id);
        db.objects.insert(id, (kind, bytes));
    }
    let mut hosts = super::library::HostIndex::read(&db, &|| false).unwrap();
    let data = hosts.placed(&db, 3, 4, "door");
    assert_eq!(data["width_mm"], 1250.);
    assert_eq!(data["height_mm"], 2250.);
    assert_eq!(data["reveal_mm"], 125.);
}

#[test]
fn opening_dimensions_retain_exact_input_range_endpoints() {
    use super::library_objects::{Attributes, LibraryObjects};
    use serde_json::json;
    use std::collections::BTreeMap;

    let span = 1.750_000_014_f64;
    let rise = span / 2. * 1000.;
    let mut door = vec![0; 139];
    door[123..131].copy_from_slice(&span.to_le_bytes());
    door[131..139].copy_from_slice(&2.1_f64.to_le_bytes());
    let mut db = Records::default();
    db.objects.insert(1, ("door", door));
    db.objects.insert(2, ("part", Vec::new()));
    let mut hosts = super::library::HostIndex::read(&db, &|| false).unwrap();
    let data = hosts.placed(&db, 1, 2, "door");
    let width = data["width_mm"].as_f64().unwrap();
    assert_eq!(width / 2., rise);
    assert!(super::round(rise) > super::round(width) / 2.);

    let row = json!({"whole":true,"definition":{"name":"Porch","library_id":"gsm.porch","category":"door","types":{"Standard":{}},
        "parameters":[{"name":"Width","value":1600},{"name":"Height","value":2100},
            {"name":"Rise","value":800,"input":{"id":"rise","max_expr":"Width / 2"}}],
        "forms":[{"plane":"xz","profile":[["-Width / 2",0],["Width / 2",0],[0,"Rise"]],"from":0,"to":40}]}});
    let at = |height| BTreeMap::from([("Width".to_owned(), json!(width)), ("Rise".to_owned(), json!(height))]);
    let placed = BTreeMap::from([(1, at(rise)), (3, at(600.)), (4, at(rise + 0.001))]);
    let found = BTreeMap::from([(("guid".into(), "revision".into()), vec![(row, placed)])]);
    let mut objects = LibraryObjects::new(found, |_| None, &Default::default());
    let names = HashMap::new();
    let attributes = Attributes { surfaces: &names, lines: &names, fills: &names };
    let mut take = |id| objects.take_opening(id, [super::round(width), 2100., 0.], 240., false, &attributes);
    let first = take(1).unwrap();
    assert_eq!(first.values["Rise"], rise);
    assert_eq!(first.values["Width"], width);
    assert_eq!(first.definition, take(3).unwrap().definition);
    assert!(take(4).is_none());
}

#[test]
fn polygonal_opening_context_uses_the_hosting_axis_depth() {
    let wall_id = Id::from_be_bytes([1; 16]);
    let door_id = Id::from_be_bytes([2; 16]);
    let part_id = Id::from_be_bytes([3; 16]);
    let mut wall = vec![0; 700];
    let mut door = vec![0; 320];
    wall[..16].copy_from_slice(&door_id.to_be_bytes());
    door[..16].copy_from_slice(&wall_id.to_be_bytes());
    let put = |bytes: &mut [u8], at: usize, n: f64| bytes[at..at + 8].copy_from_slice(&n.to_le_bytes());
    // The nominal wall is 210 mm thick. Its contour is 300 mm deep at the jamb.
    let at = 126;
    put(&mut wall, at + 16, 4.);
    put(&mut wall, at + 77, 0.21);
    put(&mut wall, at + 85, 0.21);
    put(&mut wall, at + 153, 3.);
    wall[at + 209] = 1;
    wall[at + 210..at + 214].copy_from_slice(&247_u32.to_le_bytes());
    wall[at + 215] = 31;
    wall[at + 249] = 5;
    wall[at + 257] = 1;
    wall[at + 14 + 247 + 225] = 1;
    for (j, x) in [0., 0., 4., 0., 4., 0.3, 0., 0.3, 0., 0.].into_iter().enumerate() {
        put(&mut wall, at + 277 + j * 8, x);
    }
    put(&mut door, 123, 1.);
    put(&mut door, 131, 2.);
    door[207] = 6;
    put(&mut door, 255, 1.);
    let mut db = Records::default();
    for (id, kind, bytes) in [(wall_id, "wall", wall), (door_id, "door", door), (part_id, "part", Vec::new())] {
        db.groups.entry(kind).or_default().push(id);
        db.objects.insert(id, (kind, bytes));
    }
    for (normal, expected) in [(1., 300.), (0., 210.)] {
        // A missing direction leaves the wall without an opening-aligned axis.
        put(&mut db.objects.get_mut(&door_id).unwrap().1, 279, normal);
        let mut hosts = super::library::HostIndex::read(&db, &|| false).unwrap();
        let data = hosts.placed(&db, door_id, part_id, "door");
        assert_eq!(data["wall_thickness_mm"], expected);
        assert_eq!(data["wall_height_mm"], 3000.);
    }
}

#[test]
fn polygonal_opening_context_measures_each_insert_independently_of_link_order() {
    let [wall, first, second, part] = [1, 2, 3, 4].map(|i| Id::from_be_bytes([i; 16]));
    let put = |bytes: &mut [u8], at: usize, n: f64| bytes[at..at + 8].copy_from_slice(&n.to_le_bytes());
    // Both starts are on the same straight face. The opposite face steps
    // from 300 mm to 500 mm between them.
    let mut profile = vec![0; 700];
    let at = 126;
    for (field, value) in [(16, 4.), (77, 0.21), (85, 0.21), (153, 3.)] {
        put(&mut profile, at + field, value);
    }
    profile[at + 209] = 1;
    profile[at + 210..at + 214].copy_from_slice(&295_u32.to_le_bytes());
    profile[at + 215] = 31;
    profile[at + 249] = 7;
    profile[at + 257] = 1;
    profile[at + 14 + 295 + 225] = 1;
    for (i, x) in [0., 0., 4., 0., 4., 0.5, 2., 0.5, 2., 0.3, 0., 0.3, 0., 0.].into_iter().enumerate() {
        put(&mut profile, at + 277 + i * 8, x);
    }
    let mut db = Records::default();
    db.objects.insert(wall, ("wall", profile));
    db.groups.entry("wall").or_default().push(wall);
    db.objects.insert(part, ("part", Vec::new()));
    for (id, x) in [(first, 1.), (second, 3.)] {
        let mut door = vec![0; 340];
        door[..16].copy_from_slice(&wall.to_be_bytes());
        for (field, value) in [(123, 1.), (131, 2.), (255, x), (279, 1.), (295, 0.14), (303, 0.06), (311, 0.012), (319, 0.03), (327, 0.05)]
        {
            put(&mut door, field, value);
        }
        door[335] = u8::from(id == first);
        door[207] = 6;
        if id == second {
            door[207] = 8;
            door.splice(211..211, [b'B', 0, b'2', 0]);
        }
        db.groups.entry("door").or_default().push(id);
        db.objects.insert(id, ("door", door));
    }
    for [a, b] in [[first, second], [second, first]] {
        let bytes = &mut db.objects.get_mut(&wall).unwrap().1;
        bytes[..16].copy_from_slice(&a.to_be_bytes());
        bytes[16..32].copy_from_slice(&b.to_be_bytes());
        let mut hosts = super::library::HostIndex::read(&db, &|| false).unwrap();
        for (id, depth) in [(second, 500.), (first, 300.)] {
            let data = hosts.placed(&db, id, part, "door");
            assert_eq!(data["wall_thickness_mm"], depth);
            assert_eq!(data["reveal_mm"], 140.);
            assert_eq!(
                data["built_in_reveal"],
                serde_json::json!({
                    "enabled":id==first, "head_mm":60., "sill_mm":12., "left_mm":30., "right_mm":50.
                })
            );
        }
    }
    let mut hosts = super::library::HostIndex::read(&db, &|| false).unwrap();
    db.objects.get_mut(&first).unwrap().1[335] = 2;
    assert!(hosts.placed(&db, first, part, "door").get("built_in_reveal").is_none());
    db.objects.get_mut(&second).unwrap().1.truncate(332);
    assert!(hosts.placed(&db, second, part, "door").get("built_in_reveal").is_none());
}

// The file signature is identical in AC27 and AC30. In revision 131 the
// repeated class id and its version list are followed by section lengths.
// Keep the field offsets used by the typed readers independent of this
// directory. Only consume known layouts, never scan a payload for a version.
fn element_fields(kind: &str, data: &mut Vec<u8>) -> Result<()> {
    // (revision offset, version count, directory words, contains model data)
    let (at, count, words, spatial) = match kind {
        "profile" | "circle-profile" => (39, 5, 3, false),
        "line-marker" | "witness-position" => (41, 3, 3, false),
        "selection-group" | "interior-plane" => (43, 4, 4, false),
        "interior-elevation" | "elevation" | "section" => (45, 5, 5, false),
        "drawing" | "hatch" | "document-element" | "witness-text" | "note" | "label" | "picture" => (47, 6, 6, false),
        "dimension" => (49, 7, 6, false),
        "border" | "arc" => (49, 7, 7, false),
        "witness" => (51, 6, 6, false),
        "line" => (53, 7, 7, false),
        "beamseg" | "colseg" => (45, 7, 5, true),
        "wall" | "morph" | "railing" | "curtain-wall" => (47, 6, 6, true),
        "column" => (49, 7, 5, true),
        "floor" | "stair" | "opening" => (51, 6, 6, true),
        "beam" => (53, 7, 5, true),
        "object" | "tread" | "riser" | "railing-node" => (53, 7, 7, true),
        "door" | "window" | "shell" | "stair-member" => (55, 8, 8, true),
        "roof" | "multi-roof" => (59, 8, 8, true),
        _ => return Ok(()),
    };
    let v = Data(data);
    if v.short(at) != Ok(131) || v.short(at + 2) != Ok(3) || v.id(at + 6)? != v.id(0)? {
        return Ok(());
    }
    require(v.short(at + 22)? == count, "element version table")?;
    let start = at + 24 + count * 2;
    let mut end = start + words * 4;
    if spatial {
        let extra = v.int(start + 16)?;
        require(extra == 98, "model field directory")?;
        end += extra;
    }
    // The wall header itself lost a word. Keep the revision and the full
    // repeated class id for consumers that need a revision-specific field.
    let first = start + if kind == "wall" { 4 } else { 0 };
    require(end <= data.len(), "short element directory")?;
    data.drain(first..end);
    // A few sections have a second length word or new flags before the
    // placement, attachment or reference fields.
    let (offset, len) = match kind {
        "beam" => (627, 4),
        "column" => (623, 4),
        "colseg" => (164, 4),
        "opening" => (170, 4),
        "door" | "window" => (super::openings::station_at(Data(data))? + 101, 4),
        "witness" => (158, 18),
        "dimension" => (357, 1),
        _ => return Ok(()),
    };
    require(offset + len <= data.len(), "short element section")?;
    data.drain(offset..offset + len);
    Ok(())
}

// Read the directory first and visit allocations in disk order. Project length
// bounds addresses, never the number of bytes to allocate at once.
pub(super) fn decode(file: std::fs::File, progress: &Progress, cancelled: &dyn Fn() -> bool) -> Result<Records> {
    use openarchistudio_core::memory::Budget;
    use std::io::{BufReader, Read, Seek, SeekFrom};
    let length = file.metadata().map_err(|e| e.to_string())?.len();
    let budget = Budget::start(0, 1)?.unwrap_or_else(Budget::none);
    let check = || -> Result<()> {
        if cancelled() {
            return Err(openarchistudio_core::progress::CANCELLED.into());
        }
        progress.check()?;
        budget.check()
    };
    let mut reader = BufReader::with_capacity(256 << 10, file);
    let mut position = 0u64;
    let mut read = |offset: u64, size: usize, buf: &mut Vec<u8>| -> Result<()> {
        check()?;
        require(offset <= length && size as u64 <= length - offset, "allocation extent")?;
        if offset != position {
            reader.seek(SeekFrom::Start(offset)).map_err(|e| e.to_string())?;
        }
        buf.clear();
        reserve(buf, size, &budget)?;
        buf.resize(size, 0);
        for chunk in buf.chunks_mut(1 << 20) {
            check()?;
            reader.read_exact(chunk).map_err(|e| e.to_string())?;
        }
        position = offset + size as u64;
        Ok(())
    };
    let mut header = Vec::new();
    read(0, 67, &mut header)?;
    let b = Data(&header);
    require(b.0.starts_with(b"ROF FDB ") && b.short(38)? == 65000, "expected an Archicad ROF FDB project")?;
    let base = b.int(63)? as u64 * 16 + 32;
    require(base > 32 && base < length, "root extent")?;
    let mut rows = Vec::new();
    let mut class_bytes = None;
    let mut directory = false;
    let mut pos = 32;
    let mut buf = Vec::new();
    while pos < base {
        read(pos, 8, &mut header)?;
        let h = Data(&header);
        require(h.bytes(0, 2)? == b"BL", "root block")?;
        let size = h.int(2)? as u64 * 16;
        require(size > 0 && size <= base - pos, "root block length")?;
        let tag = h.short(6)?;
        if matches!(tag, 65001 | 65003) {
            read(pos, usize::try_from(size).map_err(|_| "directory extent")?, &mut buf)?;
            let x = Data(&buf).block(0)?;
            let len = x.int(27)?;
            if tag == 65001 {
                require(class_bytes.is_none() && len <= 65536 * 16, "invalid class table")?;
                class_bytes = Some(x.bytes(31, len)?.to_vec());
            } else {
                require(!directory && len >= 40 && (len - 40).is_multiple_of(30), "directory size")?;
                directory = true;
                for row in x.bytes(71, len - 40)?.as_chunks::<30>().0 {
                    let row = Data(row);
                    let tag = row.short(0)?;
                    let units = row.int(10)?;
                    if units == 0 {
                        require(tag == 65502, "directory row")?;
                        continue;
                    }
                    let start = row.long(2)? as u64;
                    require(start <= (length - base) / 16, "allocation offset")?;
                    let i = base + start * 16;
                    let size = units.checked_mul(16).ok_or("allocation size")?;
                    require(size as u64 <= length - i, "allocation outside file")?;
                    if rows.len().is_multiple_of(8192) {
                        check()?;
                        rows.try_reserve(1).map_err(|e| e.to_string())?;
                    }
                    rows.push((i, size, tag, row.id(14)?));
                }
            }
        }
        pos += size;
    }
    // Do not retain the root directory allocation for the rest of the read.
    drop(buf);
    let mut buf = Vec::new();
    let classes = Data(class_bytes.as_deref().ok_or("missing class table")?);
    require(directory, "missing directory")?;
    rows.sort_unstable();
    // Bound cumulative decoding work relative to the actual packed data, not
    // the length of a possibly sparse file. Retained bytes have a separate cap.
    let packed = rows.iter().map(|r| r.1).fold(0usize, usize::saturating_add);
    let mut expanded = packed.saturating_mul(64).max(64 << 20);
    let mut remaining = expanded;
    let mut retained = budget.left().unwrap_or(u64::MAX);
    let mut seen = HashSet::new();
    let mut db = Records::default();
    progress.phase(openarchistudio_i18n::ui_msg!("Reading elements"), rows.len() as u64, 3, 9);
    for (i, size, tag, expected) in rows {
        require(i >= pos, "overlapping allocations")?;
        pos = i + size as u64;
        let unpacked;
        let mut x = if tag == 65400 {
            unpacked = group(size, |at, n, dst| read(i + at as u64, n, dst), &mut buf, &mut expanded, &budget)
                .map_err(|e| format!("PLN group at {i}: {e}"))?;
            Data(&unpacked)
        } else {
            read(i, size, &mut buf)?;
            let x = Data(&buf);
            let item = x.block(0)?;
            require(item.short(6)? == tag && item.0.len() == size && item.id(11)? == expected, "allocation mismatch")?;
            x
        };
        while !x.0.is_empty() {
            check()?;
            let raw = x.block(0)?;
            x = Data(&x.0[raw.0.len()..]);
            let ty = raw.short(6)?;
            if ty == 65500 {
                continue;
            }
            let guid = raw.id(11)?;
            require(seen.insert(guid), "invalid or duplicate object id")?;
            let class = classes.id(ty * 16)?;
            let archived = class == super::embedded::ARCHIVED;
            if archived && (raw.byte(8)? != 1 || guid == 0) {
                continue;
            }
            let Some(mut data) =
                payload(raw, archived, &mut remaining, &budget, &check).map_err(|e| format!("PLN record {guid:032x}: {e}"))?
            else {
                db.archive_issues.push((guid, "archive library entry exceeds 128 MiB"));
                continue;
            };
            require(Data(&data).id(0)? == class, "class mismatch")?;
            *db.classes.entry(class).or_default() += 1;
            if let Some(kind) = role(class) {
                // Keep binary parts and pictures for the ordinary library
                // reader. Standalone scripts do not define a placeable part.
                if archived && let Ok(asset) = super::embedded::file(Data(&data)) {
                    let Some((leaf, _)) = asset else { continue };
                    if leaf.rsplit_once('.').is_some_and(|(_, ext)| ext.eq_ignore_ascii_case("gdl")) {
                        db.archive_issues.push((guid, "standalone archive GDL script was not evaluated"));
                        continue;
                    }
                }
                retained = retained.checked_sub(data.len() as u64).ok_or("PLN: decoded data exceeds available memory")?;
                element_fields(kind, &mut data)?;
                db.groups.entry(kind).or_default().push(guid);
                db.objects.insert(guid, (kind, data));
            }
        }
        progress.step(1);
    }
    Ok(db)
}
