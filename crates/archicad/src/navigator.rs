//! Navigator order and inherited settings shared by saved views and the Publisher.
use super::*;

const ORDER: [u8; 16] = 0xbb8f78336c8e8d4aa816705f8d1ce5c6u128.to_be_bytes();
const CLONE_OPTIONS: Id = 0xc81794c4780bce4aa24c471ea3823aee;

fn fields(v: Data<'_>) -> impl Iterator<Item = (u8, usize)> + '_ {
    v.0.windows(17).enumerate().filter_map(|(i, w)| (w[1..] == ORDER).then_some((w[0], i + 17)))
}

/// A single child is a direct link. A parent uses the same relation in
/// the other direction. Neither link has a count prefix.
pub(super) fn children(v: Data<'_>, limit: usize) -> Result<Option<Vec<Id>>> {
    let mut list = None;
    for (tag, at) in fields(v) {
        let (start, count) = match tag {
            0x01 => (at + 4, v.int(at)?),
            0x11 => (at, 1),
            0x12 => continue,
            _ => return Err("unknown navigator relation".into()),
        };
        require(list.is_none(), "ambiguous navigator order")?;
        require(count <= limit && count <= v.0.len().saturating_sub(start) / 16, "navigator sequence length")?;
        list = Some((0..count).map(|i| v.id(start + 16 * i)).collect::<Result<_>>()?);
    }
    Ok(list)
}

pub(super) fn parent(v: Data<'_>) -> Option<Id> {
    let mut links = fields(v).filter(|&(tag, _)| tag == 0x12);
    let id = v.id(links.next()?.1).ok()?;
    links.next().is_none().then_some(id)
}

pub(super) fn clone_folder(db: &Records, id: Id) -> bool {
    db.is(id, "navigator-clone") && db.link(db.get(id), "project-map-folder").is_ok()
}

pub(super) fn views(db: &Records) -> impl Iterator<Item = Id> + '_ {
    db.ids("saved-view").iter().copied().chain(db.ids("navigator-clone").iter().copied().filter(|&id| !clone_folder(db, id)))
}

pub(super) fn view_link(db: &Records, v: Data<'_>) -> Result<Id> {
    let mut ids = db.many(v, "saved-view");
    ids.extend(db.many(v, "navigator-clone").into_iter().filter(|&id| !clone_folder(db, id)));
    match ids.as_slice() {
        [id] => Ok(*id),
        _ => Err("ambiguous or missing saved view".into()),
    }
}

pub(super) struct Group {
    pub id: Id,
    pub owner: Option<Id>,
    pub name: String,
    pub views: Vec<Id>,
}

/// Visit only folders reachable from the View Map. Other navigator
/// sets include project maps, layout books and publishing selections.
pub(super) fn groups(db: &Records, progress: &Progress, report: &mut Compatibility) -> Result<Vec<Group>> {
    use openarchistudio_core::browser::{MAX_DEPTH, MAX_FOLDERS};
    let mut pending: Vec<_> = db.ids("view-folder").iter().rev().map(|&id| (id, None, 1)).collect();
    let mut seen = HashSet::new();
    let mut groups = Vec::new();
    while let Some((id, owner, depth)) = pending.pop() {
        progress.check()?;
        if !seen.insert(id) || depth > MAX_DEPTH || groups.len() >= MAX_FOLDERS {
            report.partial(id, "repeated or excessive view folder");
            continue;
        }
        let v = db.get(id);
        let name = label(db, id).map(|(_, name)| name).unwrap_or_default();
        if name.trim().is_empty() {
            report.partial(id, "missing view folder label");
            continue;
        }
        let mut group = Group { id, owner, name, views: Vec::new() };
        let list = match children(v, v.0.len() / 16) {
            Ok(Some(list)) => list,
            other => {
                if other.is_err() {
                    report.partial(id, "unreadable view folder order");
                }
                db.many(v, "saved-view")
            }
        };
        let mut folders = Vec::new();
        for child in list {
            if db.is(child, "saved-view") {
                group.views.push(child);
            } else if (db.is(child, "navigator-set") || db.is(child, "navigator-clone")) && parent(db.get(child)) == Some(id) {
                if db.is(child, "navigator-set") || clone_folder(db, child) {
                    folders.push((child, Some(id), depth + 1));
                } else {
                    group.views.push(child);
                }
            } else {
                report.partial(id, "unresolved view folder member");
            }
        }
        pending.extend(folders.into_iter().rev());
        groups.push(group);
    }
    Ok(groups)
}

pub(super) fn label(db: &Records, id: Id) -> Result<(String, String)> {
    let v = db.get(id);
    let code = v.text(58)?;
    let mut name = v.text(65 + 2 * v.int(58)?)?;
    if name.is_empty() && db.is(id, "navigator-clone") {
        name = db.one(v, "project-map-folder")?.text(65)?;
    }
    Ok((code, name))
}

/// A cloned view has a second set of options for the effective view.
/// The ordinary slot can have just a backlink and no scale or window.
pub(super) fn options(db: &Records, id: Id) -> Result<Data<'_>> {
    let source = db.link(db.get(id), "view-source")?;
    let v = db.get(source);
    if !db.is(id, "navigator-clone") {
        return db.one(v, "view-options");
    }
    require(v.byte(123)? == 0x11 && v.id(124)? == CLONE_OPTIONS, "missing clone settings")?;
    let settings = v.id(140)?;
    require(db.is(settings, "view-options") && db.link(db.get(settings), "view-source")? == source, "mismatched clone settings")?;
    Ok(db.get(settings))
}

#[test]
fn cloned_plan_and_compact_publisher_keep_their_order_and_source() {
    use openarchistudio_core::{browser::Item, publish::Link};
    let key = |n| Id::from_be_bytes([n; 16]);
    let text = |offset, value: &str| {
        let mut bytes = vec![0; offset];
        bytes.extend((value.encode_utf16().count() as u32).to_le_bytes());
        bytes.extend(value.encode_utf16().flat_map(u16::to_le_bytes));
        bytes
    };
    let single = |tag, n| [[tag].as_slice(), &ORDER, &key(n).to_be_bytes()].concat();
    let mut db = Records::default();
    db.ground();
    let mut root = text(65, "Design");
    root.extend(single(0x11, 2));
    db.add(key(1), "view-folder", root);
    db.add(key(3), "project-map-folder", text(65, "Floors"));
    let mut folder = text(65, "");
    folder.extend(key(3).to_be_bytes());
    folder.extend(single(0x12, 1));
    folder.extend(single(0x11, 4));
    db.add(key(2), "navigator-clone", folder);
    let mut plan = text(65, "Workshop");
    plan.extend(key(5).to_be_bytes());
    plan.extend(single(0x12, 2));
    db.add(key(4), "navigator-clone", plan);
    let mut source = vec![0; 74];
    source.extend(key(6).to_be_bytes());
    source.resize(123, 0);
    source.push(0x11);
    for id in [CLONE_OPTIONS, key(7), db.ids("story")[0]] {
        source.extend(id.to_be_bytes());
    }
    db.add(key(5), "view-source", source);
    db.add(key(6), "view-options", vec![5; 16]);
    db.add(key(7), "view-options", [key(5).to_be_bytes(), key(8).to_be_bytes()].concat());
    let mut scale = vec![0; 51];
    scale[47] = 50;
    db.add(key(8), "view-scale", scale);
    db.add(key(10), "publisher-name", text(63, "Issue"));
    let mut publish = single(0x11, 12);
    publish.extend(key(10).to_be_bytes());
    db.add(key(11), "navigator-set", publish);
    let mut branch = single(0x12, 11);
    branch.extend(single(0x11, 13));
    branch.extend(key(2).to_be_bytes());
    db.add(key(12), "publisher-item", branch);
    let mut leaf = single(0x12, 12);
    leaf.extend(key(4).to_be_bytes());
    db.add(key(13), "publisher-item", leaf);

    let progress = Progress::new();
    for complete in [true, false] {
        let mut project = Project::new(&db, &progress).unwrap();
        if complete {
            project.saved_views().unwrap();
        }
        project.publishers().unwrap();
        let m = &project.session.model;
        let view = native_guid(key(4));
        let tree = m.publish_sets["Issue"].selection.as_ref().unwrap();
        assert_eq!(tree.items.len(), 2);
        assert_eq!(tree.items[1].parent, Some(native_guid(key(12))));
        assert_eq!(tree.items[1].link, Link::View { target: view });
        if complete {
            let floors = &m.browser.views.folders[0].folders[0];
            assert_eq!(floors.name, "Floors");
            assert_eq!(floors.guid, native_guid(key(2)));
            assert_eq!(floors.items, [Item::View(view)]);
            assert_eq!(m.browser.sources[0].scale, 50.);
            assert_eq!(m.print_sets["Issue"].views, [view]);
        } else {
            assert!(!m.print_sets.contains_key("Issue"));
            assert!(tree.views(m, None).is_err());
        }
    }
    let mut list = vec![1];
    list.extend(ORDER);
    list.extend(2u32.to_le_bytes());
    list.extend(key(15).to_be_bytes());
    assert!(children(Data(&list), 2).is_err());
    list.extend(key(14).to_be_bytes());
    assert_eq!(children(Data(&list), 2).unwrap(), Some(vec![key(15), key(14)]));
    list.extend(single(0x11, 15));
    assert!(children(Data(&list), 3).is_err());
}
