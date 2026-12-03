//! Swapping a library: every copy of library A's components, styles and variables that a document
//! uses is re-pointed to the asset of the same name in library B (a design system moved to another
//! library, or a theme library swapped for another). Instances keep their overrides (by layer and
//! property names, as when swapping an instance), styled and bound layers follow, and what B has
//! no match for stays on A and is reported.
//!
//! [`swap_local`] is the same move for what the file itself holds: its own components, styles and
//! variables re-pointed to the library copies of the same ids (a module file copied from the big
//! file the library publishes) or names, with the local ones optionally removed afterwards. Both
//! build a [`Source`] of what moves where and share [`repoint`].

use std::collections::{BTreeMap, BTreeSet};

use figcraft_doc::proto::Action;
use figcraft_doc::{
    Document, ImportedComponent, ImportedRecord, LibraryManifest, NodeId, NodeKind, PropDef, PublishedLibrary, Variable, VariableValue,
};
use serde_json::Value;

use crate::cmd::component::{main_of, point_instance};
use crate::cmd::variables::forget_variables;
use crate::components::inside_instance;
use crate::library::{
    asset_root, closure, component_version, import, import_styles, import_variables, is_remote_collection, is_remote_style, is_remote_variable,
    local_collections, local_components, local_styles, origin, prune, record_of, same_asset, set_component_record, set_record, style_links,
    swap_props,
};
use crate::params::id_of;
use crate::{EngineError, Result};

/// What a swap did: how many copies moved to the other library, and the names of those it has no
/// match for (still from the old library).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Swapped {
    pub components: usize,
    pub styles: usize,
    pub variables: usize,
    pub unmatched: Vec<String>,
    /// The old library's copies the swap removed because nothing in the document used them before
    /// it (an imported component no instance shows, a variable nothing binds), named as in
    /// `unmatched`. Copies that went because what used them moved to the other library aren't
    /// listed.
    pub dropped: Vec<String>,
    /// Nothing of the old library is used any more: it was removed from the document.
    pub removed: bool,
}

/// The main component a layer of A's copy `a_main` maps to in B's copy rooted at `b_root`: the
/// variant of the same name in a set, else the component itself (a set's default variant when B
/// has a set for a plain component).
fn b_main(doc: &Document, a_main: NodeId, a_root: NodeId, b_root: NodeId) -> Option<NodeId> {
    let b = doc.node(b_root)?;
    match (&b.kind, a_main == a_root) {
        (NodeKind::ComponentSet { .. }, false) => {
            let name = &doc.node(a_main)?.name;
            b.children.iter().copied().find(|c| doc.node(*c).is_some_and(|n| n.name == *name && matches!(n.kind, NodeKind::Component { .. })))
        }
        _ => main_of(doc, b_root),
    }
}

/// Local style id → the library's style id, matched by name and type (the rest go to `unmatched`).
fn match_styles(doc: &Document, recs: &[ImportedRecord], m: &LibraryManifest, unmatched: &mut Vec<String>) -> BTreeMap<String, String> {
    let mut keys = BTreeMap::new();
    for r in recs {
        let Some(st) = doc.style(&r.local) else { continue };
        let kind = st.kind.type_name();
        match m.styles.iter().find(|x| x.published && x.name == st.name && x.kind == kind) {
            Some(x) => {
                keys.insert(r.local.clone(), x.id.clone());
            }
            None => unmatched.push(format!("style {}", st.name)),
        }
    }
    keys
}

/// (local component root, the library's component id) by name; the rest go to `unmatched`.
fn match_components(doc: &Document, records: &[ImportedComponent], m: &LibraryManifest, unmatched: &mut Vec<String>) -> Vec<(NodeId, NodeId)> {
    let mut pairs = Vec::new();
    for r in records {
        let name = doc.node(r.root).map(|n| n.name.clone()).unwrap_or_default();
        match m.components.iter().find(|a| a.published && a.name == name) {
            Some(a) => pairs.push((r.root, a.id)),
            None => unmatched.push(format!("component {name}")),
        }
    }
    pairs
}

/// `from`'s copies in `doc`, each by its local id with its name as [`Swapped::dropped`] gives it.
fn copies_of(doc: &Document, from: &str) -> Vec<(String, String)> {
    let libs = &doc.libraries;
    let coll_name = |id: &str| doc.variables.collection_by_id(id).map(|c| c.name.clone()).unwrap_or_default();
    let components = libs
        .components
        .iter()
        .filter(|r| r.library == from)
        .map(|r| (format!("node {}", r.root.0), format!("component {}", doc.node(r.root).map(|n| n.name.as_str()).unwrap_or_default())));
    let styles = libs
        .styles
        .iter()
        .filter(|r| r.library == from)
        .map(|r| (format!("style {}", r.local), format!("style {}", doc.style(&r.local).map(|st| st.name.as_str()).unwrap_or_default())));
    let variables = libs.variables.iter().filter(|r| r.library == from).map(|r| {
        let name = doc.variables.get_by_id(&r.local).map(|v| format!("{}/{}", coll_name(&v.collection), v.name)).unwrap_or_default();
        (format!("variable {}", r.local), format!("variable {name}"))
    });
    let collections = libs
        .collections
        .iter()
        .filter(|r| r.library == from)
        .map(|r| (format!("collection {}", r.local), format!("collection {}", coll_name(&r.local))));
    components.chain(styles).chain(variables).chain(collections).collect()
}

/// A layer's explicit modes after a swap: a mode of A's collection becomes B's mode of the same
/// name (`colls`: A's collection → B's, and A's mode ids → B's), and stays as well while that
/// collection still has a variable on A (`still_a`). A mode the layer already chose of B's
/// collection wins over one moved from A's.
fn move_modes(
    old: BTreeMap<String, String>,
    colls: &BTreeMap<String, (String, BTreeMap<String, String>)>,
    still_a: &BTreeSet<String>,
) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let mut moved = Vec::new();
    for (c, mode) in old {
        match colls.get(&c).and_then(|(b, modes)| modes.get(&mode).map(|bm| (b.clone(), bm.clone()))) {
            Some(to) => {
                moved.push(to);
                if still_a.contains(&c) {
                    out.insert(c, mode);
                }
            }
            None => {
                out.insert(c, mode);
            }
        }
    }
    for (c, mode) in moved {
        out.entry(c).or_insert(mode);
    }
    out
}

/// What a swap moves where, as the swap's two kinds build it: every id is the document's own, every
/// key the target library's.
#[derive(Default)]
struct Source {
    /// (component or set root here, the library's asset id).
    pairs: Vec<(NodeId, NodeId)>,
    /// Style id here → the library's.
    styles: BTreeMap<String, String>,
    /// Variable id here → the library's.
    vars: BTreeMap<String, String>,
    /// Collection id here → the library's.
    colls: BTreeMap<String, String>,
    /// Every variable on the source side, moved or not: a collection of one that stays keeps the
    /// modes layers chose of it.
    holders: Vec<String>,
    /// The source collections whose extensions in this file stay (and are listed) after the swap.
    extended: BTreeSet<String>,
    /// The names nothing matched, as [`Swapped::unmatched`] lists them: components, styles, variables.
    unmatched: [Vec<String>; 3],
    /// Also re-point what library swaps leave: instances inside instances, instance swap
    /// definitions, and the variables local styles bind.
    local: bool,
}

/// What [`repoint`] moved, for what follows it.
#[derive(Default)]
struct Moved {
    /// Component (each variant) here → the library copy's.
    mains: BTreeMap<NodeId, NodeId>,
    /// Component or set root here → the library copy's root.
    roots: BTreeMap<NodeId, NodeId>,
    styles: BTreeMap<String, String>,
    vars: BTreeMap<String, String>,
    colls: BTreeMap<String, String>,
}

/// Whether layer `id` is the document's own (not in the library store).
fn outside(doc: &Document, store: Option<NodeId>, id: NodeId) -> bool {
    store.is_none_or(|s| doc.page_of(id) != Some(s))
}

/// The ids of the variables copied from a library.
fn remote_variables(doc: &Document) -> BTreeSet<String> {
    doc.libraries.variables.iter().map(|r| r.local.clone()).collect()
}

/// The library's published collection named `name`.
fn lib_collection<'a>(to: &'a PublishedLibrary, name: &str) -> Option<&'a figcraft_doc::Collection> {
    to.doc.variables.collections.iter().find(|c| c.name == name && to.manifest.collection(&c.id).is_some_and(|x| x.published))
}

/// The library's published variable of `v`'s name and kind in its collection named `cname`.
fn lib_variable<'a>(to: &'a PublishedLibrary, cname: &str, v: &Variable) -> Option<&'a Variable> {
    let c = lib_collection(to, cname)?;
    to.doc
        .variables
        .variables
        .iter()
        .find(|x| x.collection == c.id && x.name == v.name && x.kind == v.kind && to.manifest.variable(&x.id).is_some_and(|y| y.published))
}

fn collection_name(doc: &Document, id: &str) -> String {
    doc.variables.collection_by_id(id).map(|c| c.name.clone()).unwrap_or_default()
}

/// Variable id here → the library's, by collection and variable name and type (the rest go to
/// `unmatched`).
fn match_variables(doc: &Document, to: &PublishedLibrary, ids: &[String], unmatched: &mut Vec<String>) -> BTreeMap<String, String> {
    let mut keys = BTreeMap::new();
    for id in ids {
        let Some(v) = doc.variables.get_by_id(id) else { continue };
        let cname = collection_name(doc, &v.collection);
        match lib_variable(to, &cname, v) {
            Some(x) => {
                keys.insert(id.clone(), x.id.clone());
            }
            None => unmatched.push(format!("variable {cname}/{}", v.name)),
        }
    }
    keys
}

/// The source of a library swap: `from`'s copies the document uses, matched by name to `to`'s.
fn library_source(doc: &Document, from: &str, to: &PublishedLibrary) -> Source {
    let m = &to.manifest;
    let store = doc.library_store();
    let mut src = Source::default();
    // Components: A's copies the document's own instances show (those only other copies use go
    // with them), matched by name to B's published components.
    let shown: BTreeSet<NodeId> = doc
        .nodes()
        .filter(|n| outside(doc, store, n.id) && !inside_instance(doc, n.id))
        .filter_map(|n| match &n.kind {
            NodeKind::Instance { component, .. } => asset_root(doc, *component),
            _ => None,
        })
        .collect();
    let records: Vec<ImportedComponent> = doc.libraries.components.iter().filter(|r| r.library == from && shown.contains(&r.root)).cloned().collect();
    src.pairs = match_components(doc, &records, m, &mut src.unmatched[0]);
    // Styles the document's own layers link to: by name and type.
    let linked: BTreeSet<String> = doc.nodes().filter(|n| outside(doc, store, n.id)).flat_map(|n| style_links(n).cloned()).collect();
    let style_recs: Vec<ImportedRecord> = doc.libraries.styles.iter().filter(|r| r.library == from && linked.contains(&r.local)).cloned().collect();
    src.styles = match_styles(doc, &style_recs, m, &mut src.unmatched[1]);
    // Variables the document's own layers bind or its own variables alias or calculate from.
    let remote = remote_variables(doc);
    let aliases = doc
        .variables
        .variables
        .iter()
        .filter(|v| !remote.contains(&v.id))
        .flat_map(|v| v.values.values())
        .flat_map(|x| x.references().into_iter().cloned());
    let used: BTreeSet<String> = doc.nodes().filter(|n| outside(doc, store, n.id)).flat_map(|n| n.bound.values().cloned()).chain(aliases).collect();
    let var_ids: Vec<String> =
        doc.libraries.variables.iter().filter(|r| r.library == from && used.contains(&r.local)).map(|r| r.local.clone()).collect();
    src.vars = match_variables(doc, to, &var_ids, &mut src.unmatched[2]);
    src.colls = doc
        .libraries
        .collections
        .iter()
        .filter(|r| r.library == from)
        .filter_map(|r| lib_collection(to, &collection_name(doc, &r.local)).map(|c| (r.local.clone(), c.id.clone())))
        .collect();
    src.holders = doc.libraries.variables.iter().filter(|r| r.library == from).map(|r| r.local.clone()).collect();
    src.extended = doc.libraries.collections.iter().filter(|r| r.library == from).map(|r| r.local.clone()).collect();
    src
}

/// Import `src`'s components from `to`; returns the mains and roots they map to, and notes the
/// variants `to` has no match for.
fn import_components(doc: &mut Document, to: &PublishedLibrary, src: &mut Source, out: &mut Swapped) -> Result<Moved> {
    let mut moved = Moved::default();
    let keys: Vec<NodeId> = src.pairs.iter().map(|(_, k)| *k).collect();
    let map = if keys.is_empty() { BTreeMap::new() } else { import(doc, to, &keys, false)? };
    for (a_root, key) in &src.pairs {
        let Some(b_root) = map.get(key).copied() else { continue };
        moved.roots.insert(*a_root, b_root);
        let a_mains: Vec<NodeId> = match doc.node(*a_root).map(|n| &n.kind) {
            Some(NodeKind::ComponentSet { .. }) => doc.node(*a_root).map(|n| n.children.clone()).unwrap_or_default(),
            _ => vec![*a_root],
        };
        let before = moved.mains.len();
        for a in a_mains {
            match b_main(doc, a, *a_root, b_root) {
                Some(b) => {
                    moved.mains.insert(a, b);
                }
                None => src.unmatched[0].push(format!("variant {}", doc.node(a).map(|n| n.name.as_str()).unwrap_or_default())),
            }
        }
        if moved.mains.len() > before {
            out.components += 1;
        }
    }
    Ok(moved)
}

/// An instance's swap property values naming a moved main or root name its copy instead.
fn remap_swap_values(doc: &mut Document, inst: NodeId, moved: &Moved) {
    let Some(NodeKind::Instance { component, .. }) = doc.node(inst).map(|n| &n.kind) else { return };
    let swaps = swap_props(doc, *component);
    if let Ok(NodeKind::Instance { props, .. }) = doc.get_mut(inst).map(|n| &mut n.kind) {
        for k in swaps {
            if let Some(to) = props.get(&k).and_then(id_of).and_then(|c| moved.mains.get(&c).or_else(|| moved.roots.get(&c))) {
                props.insert(k, Value::from(to.0));
            }
        }
    }
}

/// Point the document's instances of moved mains at their copies, keeping props and overrides.
/// With `src.local`, instances inside instances too (a nested swap is stored as the nested
/// instance showing another main than its layer in the main does), and every instance's swap
/// values; the swap properties' definitions on local components follow as well.
fn repoint_instances(doc: &mut Document, src: &Source, moved: &Moved) -> Result<()> {
    let store = doc.library_store();
    let instances: Vec<(NodeId, Option<NodeId>)> = doc
        .nodes()
        .filter(|n| outside(doc, store, n.id) && (src.local || !inside_instance(doc, n.id)))
        .filter_map(|n| match &n.kind {
            NodeKind::Instance { component, .. } => Some((n.id, moved.mains.get(component).copied())),
            _ => None,
        })
        .filter(|(_, b)| src.local || b.is_some())
        .collect();
    for (inst, b) in instances {
        if let Some(b) = b {
            // `b` is a library copy in the store, which holds no layer outside it: no cycle to check.
            point_instance(doc, inst, b).map_err(EngineError::Other)?;
        }
        remap_swap_values(doc, inst, moved);
    }
    if src.local {
        let defs: Vec<NodeId> = doc
            .nodes()
            .filter(|n| matches!(n.kind, NodeKind::Component { .. }) && outside(doc, store, n.id) && !inside_instance(doc, n.id))
            .map(|n| n.id)
            .collect();
        let to = |c: &NodeId| moved.mains.get(c).or_else(|| moved.roots.get(c)).copied().unwrap_or(*c);
        for id in defs {
            let Ok(NodeKind::Component { props, .. }) = doc.get_mut(id).map(|n| &mut n.kind) else { continue };
            for d in props.values_mut() {
                match d {
                    PropDef::InstanceSwap { default, preferred } => {
                        *default = to(default);
                        preferred.iter_mut().for_each(|p| *p = to(p));
                    }
                    PropDef::Slot { preferred } => preferred.iter_mut().for_each(|p| *p = to(p)),
                    _ => {}
                }
            }
        }
    }
    Ok(())
}

/// Import `src`'s styles, variables and collections from `to`; returns them by the ids here and
/// the modes of each collection (its mode ids → the copy's mode of the same name), and the ids of
/// the variables copied from a library before this import (the ones the alias rewrite leaves).
fn import_assets(
    doc: &mut Document,
    to: &PublishedLibrary,
    src: &Source,
    out: &mut Swapped,
) -> (Moved, BTreeMap<String, (String, BTreeMap<String, String>)>, BTreeSet<String>) {
    let mut moved = Moved::default();
    let imported = import_styles(doc, to, &src.styles.values().cloned().collect(), false);
    moved.styles = src.styles.iter().filter_map(|(a, k)| imported.get(k).map(|b| (a.clone(), b.clone()))).collect();
    out.styles = moved.styles.len();
    let remote = remote_variables(doc);
    let vmap = import_variables(doc, to, &src.vars.values().cloned().collect(), &src.colls.values().cloned().collect(), false);
    moved.vars = src.vars.iter().filter_map(|(a, k)| vmap.variables.get(k).map(|b| (a.clone(), b.clone()))).collect();
    // Here's collection → (the copy's, here's mode id → the copy's mode of the same name).
    let mut colls: BTreeMap<String, (String, BTreeMap<String, String>)> = BTreeMap::new();
    for (a, k) in &src.colls {
        let (Some(b), Some(ac)) = (vmap.collections.get(k), doc.variables.collection_by_id(a)) else { continue };
        let modes = doc
            .variables
            .collection_by_id(b)
            .map(|bc| {
                ac.modes.iter().filter_map(|am| bc.modes.iter().find(|bm| bm.name == am.name).map(|bm| (am.id.clone(), bm.id.clone()))).collect()
            })
            .unwrap_or_default();
        moved.colls.insert(a.clone(), b.clone());
        colls.insert(a.clone(), (b.clone(), modes));
    }
    out.variables = moved.vars.len();
    (moved, colls, remote)
}

/// Re-point the layers' style links, bindings and modes, and local variables aliasing a moved one
/// (and with `local` the variables local styles bind). The library copies' own layers too: a copy
/// the target library has no match for stays (the source's, or another library's), and instances
/// placed from it later must link what the ones re-pointed here link (#2568).
fn rewrite_links(
    doc: &mut Document,
    src: &Source,
    moved: &Moved,
    colls: &BTreeMap<String, (String, BTreeMap<String, String>)>,
    remote: &BTreeSet<String>,
) {
    let (styles, vars) = (&moved.styles, &moved.vars);
    // Source collections that keep a variable on the source (one the target has no match for): a
    // layer choosing a mode of one keeps that choice next to the target's, so what still reads the
    // source variable keeps its mode.
    let still: BTreeSet<String> =
        src.holders.iter().filter(|id| !vars.contains_key(*id)).filter_map(|id| doc.variables.get_by_id(id).map(|v| v.collection.clone())).collect();
    let ids: Vec<NodeId> = doc.nodes().map(|n| n.id).collect();
    for id in ids {
        let Ok(n) = doc.get_mut(id) else { continue };
        for r in [&mut n.styles.fill, &mut n.styles.stroke, &mut n.styles.effect, &mut n.styles.grid, &mut n.styles.text] {
            if let Some(b) = r.as_ref().and_then(|s| styles.get(s)) {
                *r = Some(b.clone());
            }
        }
        if let NodeKind::Text(t) = &mut n.kind {
            t.map_text_styles(|s| Some(styles.get(s).cloned().unwrap_or_else(|| s.to_string())));
        }
        for v in n.bound.values_mut() {
            if let Some(b) = vars.get(v) {
                *v = b.clone();
            }
        }
        n.var_modes = move_modes(std::mem::take(&mut n.var_modes), colls, &still);
    }
    for v in doc.variables.variables.iter_mut().filter(|v| !remote.contains(&v.id)) {
        for r in v.values.values_mut().flat_map(VariableValue::references_mut) {
            if let Some(b) = vars.get(r.as_str()) {
                *r = b.clone();
            }
        }
    }
    if src.local {
        let local: BTreeSet<String> = doc.styles.iter().filter(|s| !is_remote_style(doc, &s.id)).map(|s| s.id.clone()).collect();
        for st in doc.styles.iter_mut().filter(|s| local.contains(&s.id)) {
            for v in st.bound.values_mut() {
                if let Some(b) = vars.get(v) {
                    *v = b.clone();
                }
            }
        }
    }
}

/// This file's collections extending a source collection: they stay on it, so they are listed.
/// shortcut: move them with their overrides (mode ids differ between libraries) when swapping
/// themes needs it.
fn extended_names(doc: &Document, src: &Source) -> Vec<String> {
    let extending = doc.variables.collections.iter().filter(|c| c.extends.as_deref().is_some_and(|e| src.extended.contains(e)));
    extending.map(|c| format!("extended collection {}", c.name)).collect()
}

/// Move `src` to the copies in `to`: import them, re-point the instances, then the style links,
/// bindings and modes. Returns the counts and the unmatched names, in the order the swap meets
/// them (components and their variants, styles, variables, the extensions that stay), and what
/// moved.
fn repoint(doc: &mut Document, to: &PublishedLibrary, mut src: Source) -> Result<(Swapped, Moved)> {
    let mut out = Swapped::default();
    let mut moved = import_components(doc, to, &mut src, &mut out)?;
    repoint_instances(doc, &src, &moved)?;
    let (assets, colls, remote) = import_assets(doc, to, &src, &mut out);
    (moved.styles, moved.vars, moved.colls) = (assets.styles, assets.vars, assets.colls);
    rewrite_links(doc, &src, &moved, &colls, &remote);
    out.unmatched = src.unmatched.iter().flatten().cloned().chain(extended_names(doc, &src)).collect();
    Ok((out, moved))
}

/// Swap the copies of library `from` in `doc` to library `to` by names (see the module docs).
pub fn swap_library(doc: &mut Document, from: &str, to: &PublishedLibrary) -> Result<Swapped> {
    if to.manifest.id == from {
        return Err(EngineError::Other("that is the same library".into()));
    }
    // Only what the document uses counts: copies nothing uses any more go first, and are listed
    // (#2569). Those the final prune takes were in use, by what moved to B.
    let before = copies_of(doc, from);
    prune(doc, from)?;
    let kept: BTreeSet<String> = copies_of(doc, from).into_iter().map(|(id, _)| id).collect();
    let dropped = before.into_iter().filter(|(id, _)| !kept.contains(id)).map(|(_, name)| name).collect();
    let (mut out, _) = repoint(doc, to, library_source(doc, from, to))?;
    out.dropped = dropped;

    // A's copies nothing uses any more go; A goes too once nothing of it is left.
    prune(doc, from)?;
    let libs = &doc.libraries;
    let left = libs.components.iter().any(|r| r.library == from)
        || libs.styles.iter().any(|r| r.library == from)
        || libs.variables.iter().any(|r| r.library == from)
        || libs.collections.iter().any(|r| r.library == from);
    if !left {
        doc.libraries_mut().enabled.retain(|l| l.id != from);
        out.removed = true;
    }
    Ok(out)
}

/// What a local swap did: how many of the file's own components, styles and variables moved to the
/// library's copies, the names still local, and the names of the local ones it removed.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SwappedLocal {
    pub components: usize,
    pub styles: usize,
    pub variables: usize,
    /// Local components (and variants), styles, variables and collections `to` has no counterpart
    /// for, all of them, used or not.
    pub unmatched: Vec<String>,
    /// The local copies removed (with `remove_local`): moved ones nothing references any more.
    pub removed: Vec<String>,
}

/// The source of a local swap: every local component, style, variable and collection (not copies
/// of a library) with a published counterpart of the same name in `to`.
fn local_source(doc: &Document, to: &PublishedLibrary) -> Source {
    let m = &to.manifest;
    let mut src = Source { local: true, ..Source::default() };
    for root in local_components(doc) {
        let name = doc.node(root).map(|n| n.name.clone()).unwrap_or_default();
        match m.components.iter().find(|a| a.published && a.name == name) {
            Some(a) => src.pairs.push((root, a.id)),
            None => src.unmatched[0].push(format!("component {name}")),
        }
    }
    for st in local_styles(doc) {
        let kind = st.kind.type_name();
        match m.styles.iter().find(|x| x.published && x.kind == kind && x.name == st.name) {
            Some(x) => {
                src.styles.insert(st.id.clone(), x.id.clone());
            }
            None => src.unmatched[1].push(format!("style {}", st.name)),
        }
    }
    let remote = remote_variables(doc);
    let var_ids: Vec<String> = doc.variables.variables.iter().filter(|v| !remote.contains(&v.id)).map(|v| v.id.clone()).collect();
    src.vars = match_variables(doc, to, &var_ids, &mut src.unmatched[2]);
    for c in local_collections(doc) {
        let found = m.collections.iter().find(|x| x.published && x.name == c.name);
        match found {
            Some(x) => {
                src.colls.insert(c.id.clone(), x.id.clone());
            }
            None => src.unmatched[2].push(format!("collection {}", c.name)),
        }
    }
    src.holders = var_ids;
    src.extended = src.colls.keys().cloned().collect();
    src
}

/// Who references what, collected in one pass over the document: the layers (and styles, and
/// variables) that name each component, style and variable, so [`remove_moved`] asks per asset
/// without walking the document again.
#[derive(Default)]
struct Uses {
    /// Component → the layers showing it: instances of it, instances holding it as a swap value,
    /// and components naming it as a swap property's default or preferred value.
    components: BTreeMap<NodeId, Vec<NodeId>>,
    /// Style → the layers linking it.
    styles: BTreeMap<String, Vec<NodeId>>,
    /// Variable → the layers binding it.
    bound: BTreeMap<String, Vec<NodeId>>,
    /// Variable → the styles binding it.
    style_bound: BTreeMap<String, Vec<String>>,
    /// Variable → the variables reading it.
    aliases: BTreeMap<String, Vec<String>>,
}

impl Uses {
    fn collect(doc: &Document) -> Self {
        let mut uses = Uses::default();
        for n in doc.nodes() {
            match &n.kind {
                NodeKind::Instance { component, props } => {
                    uses.components.entry(*component).or_default().push(n.id);
                    for c in swap_props(doc, *component).iter().filter_map(|k| props.get(k).and_then(id_of)) {
                        uses.components.entry(c).or_default().push(n.id);
                    }
                }
                NodeKind::Component { props, .. } => {
                    for d in props.values() {
                        let named: Vec<NodeId> = match d {
                            PropDef::InstanceSwap { default, preferred } => std::iter::once(*default).chain(preferred.iter().copied()).collect(),
                            PropDef::Slot { preferred } => preferred.clone(),
                            _ => Vec::new(),
                        };
                        for c in named {
                            uses.components.entry(c).or_default().push(n.id);
                        }
                    }
                }
                _ => {}
            }
            for s in style_links(n) {
                uses.styles.entry(s.clone()).or_default().push(n.id);
            }
            for v in n.bound.values() {
                uses.bound.entry(v.clone()).or_default().push(n.id);
            }
        }
        for s in &doc.styles {
            for v in s.bound.values() {
                uses.style_bound.entry(v.clone()).or_default().push(s.id.clone());
            }
        }
        for v in &doc.variables.variables {
            for r in v.values.values().flat_map(|x| x.references()) {
                uses.aliases.entry(r.clone()).or_default().push(v.id.clone());
            }
        }
        uses
    }
}

/// Whether anything outside component `root` (and outside the `gone` layers already removed)
/// shows it or one of its variants: an instance, an instance's swap value, or a swap property's
/// default or preferred value.
fn component_referenced(doc: &Document, uses: &Uses, gone: &BTreeSet<NodeId>, root: NodeId) -> bool {
    let mut names = BTreeSet::from([root]);
    if let Some(n) = doc.node(root).filter(|n| matches!(n.kind, NodeKind::ComponentSet { .. })) {
        names.extend(n.children.iter().copied());
    }
    let inside: BTreeSet<NodeId> = doc.subtree(root).into_iter().collect();
    names.iter().filter_map(|c| uses.components.get(c)).flatten().any(|n| !inside.contains(n) && !gone.contains(n))
}

/// Remove the local assets `moved` re-pointed that nothing references any more (never the
/// unmatched or still-referenced ones): components (a set only when every variant moved),
/// styles, variables, and collections left with no variable and no extension. Returns their names.
fn remove_moved(doc: &mut Document, moved: &Moved) -> Result<Vec<String>> {
    let mut removed = Vec::new();
    let uses = Uses::collect(doc);
    // The layers and styles this removes: what only they referenced goes too.
    let (mut gone_nodes, mut gone_styles) = (BTreeSet::new(), BTreeSet::new());
    for root in moved.roots.keys().copied().collect::<Vec<_>>() {
        let Some(n) = doc.node(root) else { continue };
        let whole = !matches!(n.kind, NodeKind::ComponentSet { .. }) || n.children.iter().all(|c| moved.mains.contains_key(c));
        if whole && !component_referenced(doc, &uses, &gone_nodes, root) {
            removed.push(format!("component {}", n.name));
            gone_nodes.extend(doc.subtree(root));
            doc.remove(root)?;
        }
    }
    for id in moved.styles.keys() {
        if let Some(st) = doc.style(id).filter(|_| uses.styles.get(id).is_none_or(|l| l.iter().all(|n| gone_nodes.contains(n)))) {
            removed.push(format!("style {}", st.name));
            gone_styles.insert(id.clone());
            doc.styles.retain(|s| s.id != *id);
        }
    }
    let referenced = |id: &String| {
        uses.bound.get(id).is_some_and(|l| l.iter().any(|n| !gone_nodes.contains(n)))
            || uses.style_bound.get(id).is_some_and(|l| l.iter().any(|s| !gone_styles.contains(s)))
            || uses.aliases.get(id).is_some_and(|l| l.iter().any(|v| v != id))
    };
    let gone: BTreeSet<String> = moved.vars.keys().filter(|id| !referenced(id)).cloned().collect();
    for id in &gone {
        if let Some(v) = doc.variables.get_by_id(id) {
            removed.push(format!("variable {}/{}", collection_name(doc, &v.collection), v.name));
        }
    }
    forget_variables(doc, &gone)?;
    let extended: BTreeSet<String> = doc.variables.collections.iter().filter_map(|c| c.extends.clone()).collect();
    let empty: Vec<String> =
        moved.colls.keys().filter(|c| !extended.contains(*c) && doc.variables.variables.iter().all(|v| v.collection != **c)).cloned().collect();
    for c in empty {
        if let Some(coll) = doc.variables.collection_by_id(&c) {
            removed.push(format!("collection {}", coll.name));
        }
        doc.variables.collections.retain(|x| x.id != c);
        let users: Vec<NodeId> = doc.nodes().filter(|n| n.var_modes.contains_key(&c)).map(|n| n.id).collect();
        for id in users {
            doc.get_mut(id)?.var_modes.remove(&c);
        }
    }
    Ok(removed)
}

/// What an adoption takes: the local assets that are the library's own (same id, name and kind),
/// narrowed down to those whose every reference is the library's already or adopted too.
#[derive(Default)]
struct Adoption {
    comps: BTreeSet<NodeId>,
    styles: BTreeSet<String>,
    vars: BTreeSet<String>,
    colls: BTreeSet<String>,
    /// Candidates that stay local, by the name [`SwappedLocal::unmatched`] lists, with why.
    blocked: BTreeMap<String, String>,
}

/// An asset an adoption may take, or something one needs.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Key {
    Comp(NodeId),
    Style(String),
    Var(String),
    Coll(String),
}

fn component_name(doc: &Document, id: NodeId) -> String {
    doc.node(id).map(|n| n.name.clone()).unwrap_or_default()
}

fn variable_name(doc: &Document, id: &str) -> String {
    doc.variables.get_by_id(id).map(|v| format!("{}/{}", collection_name(doc, &v.collection), v.name)).unwrap_or_default()
}

/// What one candidate needs, collected in one walk of it: `hard` is the first thing it uses that
/// is local and can't be adopted, `edges` the candidates it uses (it goes with them).
#[derive(Default)]
struct Needs {
    hard: Option<String>,
    edges: Vec<(Key, String)>,
}

impl Needs {
    /// `key` is used: fine when it is the library's already (or none of this file's), an edge
    /// when a candidate, else `why` it can't be adopted.
    fn want(&mut self, doc: &Document, cands: &BTreeSet<Key>, key: Key, why: impl FnOnce() -> String) {
        let ours = match &key {
            Key::Style(id) => doc.style(id).is_some() && !is_remote_style(doc, id),
            Key::Var(id) => doc.variables.get_by_id(id).is_some() && !is_remote_variable(doc, id),
            Key::Coll(id) => doc.variables.collection_by_id(id).is_some() && !is_remote_collection(doc, id),
            Key::Comp(_) => true,
        };
        if !ours {
            return;
        }
        if cands.contains(&key) {
            self.edges.push((key, why()));
        } else if self.hard.is_none() {
            self.hard = Some(why());
        }
    }

    /// Component `c` (a main) is used.
    fn comp(&mut self, doc: &Document, cands: &BTreeSet<Key>, c: NodeId) {
        if doc.node(c).is_none() || doc.is_remote(c) {
            return;
        }
        let why = || format!("uses local component {}", component_name(doc, c));
        match asset_root(doc, c) {
            Some(r) => self.want(doc, cands, Key::Comp(r), why),
            None => self.hard = self.hard.take().or_else(|| Some(why())),
        }
    }

    /// An interaction's destination layer is used: it has to be in an asset the library has.
    fn dest(&mut self, doc: &Document, cands: &BTreeSet<Key>, d: NodeId) {
        if doc.node(d).is_none() || doc.is_remote(d) {
            return;
        }
        match asset_root(doc, d) {
            Some(r) => self.want(doc, cands, Key::Comp(r), || format!("uses local component {} in an interaction", component_name(doc, r))),
            None => self.hard = self.hard.take().or_else(|| Some(format!("uses local frame {} in an interaction", component_name(doc, d)))),
        }
    }

    fn style(&mut self, doc: &Document, cands: &BTreeSet<Key>, id: &str) {
        let name = || format!("uses local style {}", doc.style(id).map(|st| st.name.as_str()).unwrap_or_default());
        self.want(doc, cands, Key::Style(id.to_string()), name);
    }

    fn var(&mut self, doc: &Document, cands: &BTreeSet<Key>, id: &str) {
        self.want(doc, cands, Key::Var(id.to_string()), || format!("uses local variable {}", variable_name(doc, id)));
    }

    fn coll(&mut self, doc: &Document, cands: &BTreeSet<Key>, id: &str) {
        self.want(doc, cands, Key::Coll(id.to_string()), || format!("uses local collection {}", collection_name(doc, id)));
    }
}

/// What the layers of component `root` use: instance mains and swap values, swap definitions,
/// style links, bindings, explicit modes, and what their interactions set, read or lead to.
fn component_needs(doc: &Document, cands: &BTreeSet<Key>, root: NodeId) -> Needs {
    let mut out = Needs::default();
    for n in doc.subtree(root).into_iter().filter_map(|i| doc.node(i)) {
        match &n.kind {
            NodeKind::Instance { component, props } => {
                out.comp(doc, cands, *component);
                for c in swap_props(doc, *component).iter().filter_map(|k| props.get(k).and_then(id_of)) {
                    out.comp(doc, cands, c);
                }
            }
            NodeKind::Component { props, .. } => {
                for d in props.values() {
                    match d {
                        PropDef::InstanceSwap { default, preferred } => {
                            std::iter::once(*default).chain(preferred.iter().copied()).for_each(|c| out.comp(doc, cands, c))
                        }
                        PropDef::Slot { preferred } => preferred.iter().for_each(|c| out.comp(doc, cands, *c)),
                        _ => {}
                    }
                }
            }
            _ => {}
        }
        style_links(n).for_each(|s| out.style(doc, cands, s));
        n.bound.values().for_each(|v| out.var(doc, cands, v));
        n.var_modes.keys().for_each(|c| out.coll(doc, cands, c));
        for a in n.interactions.iter().flat_map(|it| figcraft_doc::proto::walk(&it.actions)) {
            a.variables().into_iter().for_each(|v| out.var(doc, cands, v));
            if let Action::SetVariableMode { collection, .. } = a {
                out.coll(doc, cands, collection);
            }
            if let Some(d) = a.dest() {
                out.dest(doc, cands, d);
            }
        }
    }
    out
}

/// What candidate `key` needs.
fn needs_of(doc: &Document, cands: &BTreeSet<Key>, key: &Key) -> Needs {
    let mut out = Needs::default();
    match key {
        Key::Comp(root) => return component_needs(doc, cands, *root),
        Key::Style(id) => {
            for v in doc.style(id).into_iter().flat_map(|st| st.bound.values()) {
                out.var(doc, cands, v);
            }
        }
        Key::Var(id) => {
            if let Some(v) = doc.variables.get_by_id(id) {
                let why = || format!("in local collection {}", collection_name(doc, &v.collection));
                out.want(doc, cands, Key::Coll(v.collection.clone()), why);
                v.values.values().flat_map(|x| x.references()).for_each(|r| out.var(doc, cands, r));
            }
        }
        Key::Coll(id) => {
            let why = || format!("extended collection {}", collection_name(doc, id));
            if let Some(e) = doc.variables.collection_by_id(id).and_then(|c| c.extends.as_deref()) {
                out.want(doc, cands, Key::Coll(e.to_string()), why);
            }
        }
    }
    out
}

/// Whether a record already links another local copy as the library's asset `id` would be
/// recorded (by `origin`'s library and key): adopting a second one would replace it.
fn copied_already(doc: &Document, to: &PublishedLibrary, records: &[ImportedRecord], theirs: &[ImportedRecord], id: &str) -> bool {
    let (from, key, _) = origin(doc, to, theirs, id, 0);
    record_of(records, from, key, |l| l != id).is_some()
}

/// What `doc` can adopt from `to` (see [`Adoption`]): the candidates, then those left once what
/// needs a local asset that stays goes too (a worklist over who needs what); the rest are listed
/// in [`Adoption::blocked`] with their reason.
fn adoption(doc: &Document, to: &PublishedLibrary) -> Adoption {
    let (m, lid, libs) = (&to.manifest, to.manifest.id.as_str(), &doc.libraries);
    let src = to.doc.as_ref();
    let mut cands: BTreeSet<Key> = BTreeSet::new();
    // Ids are per-file counters, so a candidate also has the library's name (and kind): the same
    // id alone may be an unrelated asset.
    // Components: asset roots of the published snapshot, which includes what published ones use.
    let published: Vec<NodeId> = m.components.iter().filter(|c| c.published).map(|c| c.id).collect();
    let roots: BTreeSet<NodeId> = closure(src, &published).into_iter().collect();
    for r in local_components(doc).into_iter().filter(|r| roots.contains(r)) {
        let same = |k: &NodeKind, l: &NodeKind| {
            matches!(
                (k, l),
                (NodeKind::Component { .. }, NodeKind::Component { .. }) | (NodeKind::ComponentSet { .. }, NodeKind::ComponentSet { .. })
            )
        };
        let (Some(n), Some(l)) = (doc.node(r), src.node(r)) else { continue };
        if n.name == l.name && same(&n.kind, &l.kind) && !libs.components.iter().any(|c| c.library == lid && c.key == r && doc.contains(c.root)) {
            cands.insert(Key::Comp(r));
        }
    }
    // Styles, variables and collections the snapshot has by id and name are candidates published
    // or not: import copies the unpublished ones a component uses along with it, so one is
    // adopted when an adopted asset uses it, and stays local otherwise.
    let mut primary: BTreeSet<Key> = cands.clone();
    for st in local_styles(doc) {
        let found = src.style(&st.id).is_some_and(|x| x.name == st.name && x.kind.type_name() == st.kind.type_name());
        if found && !copied_already(doc, to, &libs.styles, &src.libraries.styles, &st.id) {
            cands.insert(Key::Style(st.id.clone()));
            if m.style(&st.id).is_some_and(|x| x.published) {
                primary.insert(Key::Style(st.id.clone()));
            }
        }
    }
    for v in doc.variables.variables.iter().filter(|v| !is_remote_variable(doc, &v.id)) {
        let named = src.variables.get_by_id(&v.id).filter(|x| x.kind == v.kind && x.name == v.name).is_some_and(|x| {
            src.variables.collection_by_id(&x.collection).map(|c| &c.name) == doc.variables.collection_by_id(&v.collection).map(|c| &c.name)
        });
        if named && !copied_already(doc, to, &libs.variables, &src.libraries.variables, &v.id) {
            cands.insert(Key::Var(v.id.clone()));
            if m.variable(&v.id).is_some_and(|x| x.published) {
                primary.insert(Key::Var(v.id.clone()));
            }
        }
    }
    for c in local_collections(doc) {
        let found = src.variables.collection_by_id(&c.id).is_some_and(|x| x.name == c.name);
        if found && !copied_already(doc, to, &libs.collections, &src.libraries.collections, &c.id) {
            cands.insert(Key::Coll(c.id.clone()));
            if m.collection(&c.id).is_some_and(|x| x.published) {
                primary.insert(Key::Coll(c.id.clone()));
            }
        }
    }
    // Each candidate is walked once; those with a hard blocker start the worklist, and whoever
    // needs a blocked candidate is blocked in turn.
    let mut blocked: BTreeMap<Key, String> = BTreeMap::new();
    let mut needed_by: BTreeMap<Key, Vec<(Key, String)>> = BTreeMap::new();
    let mut uses: BTreeMap<Key, Vec<Key>> = BTreeMap::new();
    let mut work = Vec::new();
    for k in &cands {
        let needs = needs_of(doc, &cands, k);
        if let Some(why) = needs.hard {
            blocked.insert(k.clone(), why);
            work.push(k.clone());
        }
        for (target, why) in needs.edges {
            uses.entry(k.clone()).or_default().push(target.clone());
            needed_by.entry(target).or_default().push((k.clone(), why));
        }
    }
    while let Some(k) = work.pop() {
        for (user, why) in needed_by.remove(&k).unwrap_or_default() {
            if !blocked.contains_key(&user) {
                blocked.insert(user.clone(), why);
                work.push(user);
            }
        }
    }
    // What is adopted: the published candidates left, and whatever they use.
    let mut taken: BTreeSet<Key> = BTreeSet::new();
    let mut walk: Vec<Key> = primary.iter().filter(|k| !blocked.contains_key(*k)).cloned().collect();
    while let Some(k) = walk.pop() {
        if taken.insert(k.clone()) {
            walk.extend(uses.get(&k).into_iter().flatten().cloned());
        }
    }
    let mut a = Adoption::default();
    for k in cands {
        let why = blocked.get(&k);
        if why.is_none() && !taken.contains(&k) {
            continue;
        }
        // An unpublished candidate that stays is listed as any local asset, without a reason.
        let why = why.filter(|_| primary.contains(&k));
        match k {
            Key::Comp(id) => match why {
                Some(w) => drop(a.blocked.insert(format!("component {}", id.0), format!("component {} ({w})", component_name(doc, id)))),
                None => drop(a.comps.insert(id)),
            },
            Key::Style(id) => match why {
                Some(w) => {
                    let name = doc.style(&id).map(|s| s.name.as_str()).unwrap_or_default();
                    a.blocked.insert(format!("style {id}"), format!("style {name} ({w})"));
                }
                None if blocked.contains_key(&Key::Style(id.clone())) => {}
                None => drop(a.styles.insert(id)),
            },
            Key::Var(id) => match why {
                Some(w) => drop(a.blocked.insert(format!("variable {id}"), format!("variable {} ({w})", variable_name(doc, &id)))),
                None if blocked.contains_key(&Key::Var(id.clone())) => {}
                None => drop(a.vars.insert(id)),
            },
            Key::Coll(id) => match why {
                Some(w) => drop(a.blocked.insert(format!("collection {id}"), w.clone())),
                None if blocked.contains_key(&Key::Coll(id.clone())) => {}
                None => drop(a.colls.insert(id)),
            },
        }
    }
    a
}

/// Adopt the file's own components, styles, variables and collections `to` has under the same ids
/// (see [`Adoption`]): each adopted component moves, keeping its ids, into the library store, and
/// each asset gets the record of a copy of `to`'s, so what uses them is untouched and later
/// updates of the library reach them. Nothing is left local to remove, so nothing is removed.
fn adopt_local(doc: &mut Document, to: &PublishedLibrary) -> Result<SwappedLocal> {
    let a = adoption(doc, to);
    let (m, lid) = (&to.manifest, to.manifest.id.clone());
    // What no counterpart (or a blocked one) leaves local, in the order the other swaps list it.
    let mut unmatched = Vec::new();
    let by = |key: String, plain: String| a.blocked.get(&key).cloned().unwrap_or(plain);
    unmatched.extend(
        local_components(doc)
            .into_iter()
            .filter(|r| !a.comps.contains(r))
            .map(|r| by(format!("component {}", r.0), format!("component {}", component_name(doc, r)))),
    );
    unmatched.extend(local_styles(doc).filter(|s| !a.styles.contains(&s.id)).map(|s| by(format!("style {}", s.id), format!("style {}", s.name))));
    let vars = doc.variables.variables.iter().filter(|v| !is_remote_variable(doc, &v.id) && !a.vars.contains(&v.id));
    unmatched.extend(vars.map(|v| by(format!("variable {}", v.id), format!("variable {}", variable_name(doc, &v.id)))));
    unmatched.extend(
        local_collections(doc).filter(|c| !a.colls.contains(&c.id)).map(|c| by(format!("collection {}", c.id), format!("collection {}", c.name))),
    );
    if !a.comps.is_empty() {
        let store = doc.ensure_library_store();
        for root in &a.comps {
            let ids: BTreeMap<NodeId, NodeId> = doc.subtree(*root).into_iter().map(|i| (i, i)).collect();
            // A copy that differs from the library's is recorded as version 0: an update.
            let version = if same_asset(doc, &to.doc, *root) { component_version(to, *root) } else { 0 };
            // Keeping the world position is the way a layer moves between pages; `place` stands in
            // when that refuses.
            if doc.reparent(*root, store, None).is_err() {
                let end = doc.node(store).map_or(0, |n| n.children.len());
                doc.place(*root, store, end)?;
            }
            // Only the root is touched (by the move): touching its layers would have the next pass
            // lay them out again and change what they stored.
            set_component_record(doc, ImportedComponent { library: lid.clone(), key: *root, root: *root, version, ids });
        }
    }
    // Each style, variable and collection is the copy of the library's with its own id; `origin`
    // names the library that owns it when `to` has it from another this file links. One that
    // differs from the library's is recorded as version 0, an update.
    let copy = |doc: &Document, theirs: &[ImportedRecord], id: &str, version: u64, same: bool| {
        let (from, key, version) = origin(doc, to, theirs, id, version);
        ImportedRecord { library: from.to_string(), key: key.to_string(), local: id.to_string(), version: if same { version } else { 0 } }
    };
    let src = to.doc.as_ref();
    for id in &a.styles {
        let rec = copy(doc, &src.libraries.styles, id, m.style(id).map_or(m.version, |x| x.version), doc.style(id) == src.style(id));
        set_record(&mut doc.libraries_mut().styles, rec);
    }
    for id in &a.colls {
        let same = doc.variables.collection_by_id(id) == src.variables.collection_by_id(id);
        let rec = copy(doc, &src.libraries.collections, id, m.collection(id).map_or(m.version, |x| x.version), same);
        set_record(&mut doc.libraries_mut().collections, rec);
    }
    for id in &a.vars {
        let same = doc.variables.get_by_id(id) == src.variables.get_by_id(id);
        let rec = copy(doc, &src.libraries.variables, id, m.variable(id).map_or(m.version, |x| x.version), same);
        set_record(&mut doc.libraries_mut().variables, rec);
    }
    Ok(SwappedLocal { components: a.comps.len(), styles: a.styles.len(), variables: a.vars.len(), unmatched, removed: Vec::new() })
}

/// Move the file's own components, styles and variables to library `to`'s: by id (the default)
/// they are adopted in place; with `by_name` they are re-pointed to the copies of the same names,
/// and with `remove_local` the local ones nothing references afterwards are removed (see the
/// module docs).
pub fn swap_local(doc: &mut Document, to: &PublishedLibrary, by_name: bool, remove_local: bool) -> Result<SwappedLocal> {
    if !by_name {
        return adopt_local(doc, to);
    }
    let (out, moved) = repoint(doc, to, local_source(doc, to))?;
    let removed = if remove_local { remove_moved(doc, &moved)? } else { Vec::new() };
    Ok(SwappedLocal { components: out.components, styles: out.styles, variables: out.variables, unmatched: out.unmatched, removed })
}

#[cfg(test)]
mod tests;
