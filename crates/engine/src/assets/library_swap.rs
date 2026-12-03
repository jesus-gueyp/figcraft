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

use figcraft_doc::{
    Document, ImportedComponent, ImportedRecord, LibraryManifest, NodeId, NodeKind, PropDef, PublishedLibrary, Variable, VariableValue,
};
use serde_json::Value;

use crate::cmd::component::{main_of, point_instance};
use crate::cmd::variables::forget_variables;
use crate::components::inside_instance;
use crate::library::{
    asset_root, import, import_styles, import_variables, is_remote_style, local_collections, local_components, local_styles, prune, style_links,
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
    /// Instances inside instances that follow their main ([`derived_nested`]), found before the
    /// swap re-pointed the layers they mirror: they show local mains until the rebuild after the
    /// command, and are no use of them.
    derived: BTreeSet<NodeId>,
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

/// Whether `n`, a layer inside an instance, shows another main than the layer of the main it
/// mirrors: a swap stored as an override. A nested instance that follows its main, or whose main
/// an instance-swap property drives, is derived from the copy once the instance holding it is
/// re-pointed; pointing it directly would record "component" and "props" overrides on it and
/// cut it from its main and its property bindings.
fn swapped_nested(doc: &Document, n: &figcraft_doc::Node) -> bool {
    let NodeKind::Instance { component, .. } = &n.kind else { return false };
    let Some(mirrored) = n.source.and_then(|s| doc.node(s)) else { return true };
    // The binding sits on the layer of the main (the instance's layers carry none of their own),
    // further down the chain of mirrored layers when instances nest.
    let mut layer = Some(n);
    for _ in 0..64 {
        let Some(l) = layer else { break };
        if l.prop_refs.contains_key("mainComponent") {
            return false;
        }
        layer = l.source.and_then(|s| doc.node(s));
    }
    !matches!(&mirrored.kind, NodeKind::Instance { component: c, .. } if c == component)
}

/// Whether `n` is an instance inside an instance that just follows its main: not swapped there
/// and holding no props override of its own. Its main and swap values are derived when the
/// instance holding it rebuilds, so a swap neither re-points nor counts it.
fn derived_nested(doc: &Document, n: &figcraft_doc::Node) -> bool {
    matches!(n.kind, NodeKind::Instance { .. }) && inside_instance(doc, n.id) && !swapped_nested(doc, n) && !n.overrides.contains("props")
}

/// Point the document's instances of moved mains at their copies, keeping props and overrides.
/// With `src.local`, instances inside instances that were swapped there too (a nested swap is stored
/// as the nested instance showing another main than its layer in the main does), and every instance's swap
/// values; the swap properties' definitions on local components follow as well.
fn repoint_instances(doc: &mut Document, src: &Source, moved: &mut Moved) -> Result<()> {
    let store = doc.library_store();
    if src.local {
        moved.derived = doc.nodes().filter(|n| outside(doc, store, n.id) && derived_nested(doc, n)).map(|n| n.id).collect();
    }
    let derived = &moved.derived;
    let instances: Vec<(NodeId, Option<NodeId>)> = doc
        .nodes()
        .filter(|n| outside(doc, store, n.id) && (src.local || !inside_instance(doc, n.id)))
        .filter_map(|n| match &n.kind {
            // Inside an instance only a swap made there is re-pointed (and a props override
            // remapped); the rest follows its main, which the rebuild derives from the copy.
            NodeKind::Instance { .. } if derived.contains(&n.id) => None,
            NodeKind::Instance { .. } if inside_instance(doc, n.id) && !swapped_nested(doc, n) => Some((n.id, None)),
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
    repoint_instances(doc, &src, &mut moved)?;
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

/// Whether the library's `key` asset is the local `id`/`name` one: by id, or by name.
fn is_counterpart(by_name: bool, id: &str, name: &str, key: &str, key_name: &str) -> bool {
    if by_name {
        name == key_name
    } else {
        id == key
    }
}

/// The source of a local swap: every local component, style, variable and collection (not copies
/// of a library) with a published counterpart in `to`, by id or by name.
fn local_source(doc: &Document, to: &PublishedLibrary, by_name: bool) -> Source {
    let m = &to.manifest;
    let mut src = Source { local: true, ..Source::default() };
    for root in local_components(doc) {
        let name = doc.node(root).map(|n| n.name.clone()).unwrap_or_default();
        match m.components.iter().find(|a| a.published && is_counterpart(by_name, &root.0.to_string(), &name, &a.id.0.to_string(), &a.name)) {
            Some(a) => src.pairs.push((root, a.id)),
            None => src.unmatched[0].push(format!("component {name}")),
        }
    }
    for st in local_styles(doc) {
        let kind = st.kind.type_name();
        match m.styles.iter().find(|x| x.published && x.kind == kind && is_counterpart(by_name, &st.id, &st.name, &x.id, &x.name)) {
            Some(x) => {
                src.styles.insert(st.id.clone(), x.id.clone());
            }
            None => src.unmatched[1].push(format!("style {}", st.name)),
        }
    }
    let remote = remote_variables(doc);
    let var_ids: Vec<String> = doc.variables.variables.iter().filter(|v| !remote.contains(&v.id)).map(|v| v.id.clone()).collect();
    src.vars = if by_name {
        match_variables(doc, to, &var_ids, &mut src.unmatched[2])
    } else {
        for id in &var_ids {
            let Some(v) = doc.variables.get_by_id(id) else { continue };
            let found = to.doc.variables.get_by_id(id).filter(|x| x.kind == v.kind && m.variable(&x.id).is_some_and(|y| y.published));
            match found {
                Some(x) => {
                    src.vars.insert(id.clone(), x.id.clone());
                }
                None => src.unmatched[2].push(format!("variable {}/{}", collection_name(doc, &v.collection), v.name)),
            }
        }
        std::mem::take(&mut src.vars)
    };
    for c in local_collections(doc) {
        let found = m.collections.iter().find(|x| x.published && is_counterpart(by_name, &c.id, &c.name, &x.id, &x.name));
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
    fn collect(doc: &Document, derived: &BTreeSet<NodeId>) -> Self {
        let mut uses = Uses::default();
        for n in doc.nodes() {
            match &n.kind {
                NodeKind::Instance { .. } if derived.contains(&n.id) => {}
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
    let uses = Uses::collect(doc, &moved.derived);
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

/// Re-point the file's own components, styles and variables to the copies of the same ids (or
/// with `by_name`, names) in library `to`; with `remove_local`, remove the local ones nothing
/// references afterwards (see the module docs).
pub fn swap_local(doc: &mut Document, to: &PublishedLibrary, by_name: bool, remove_local: bool) -> Result<SwappedLocal> {
    let (out, moved) = repoint(doc, to, local_source(doc, to, by_name))?;
    let removed = if remove_local { remove_moved(doc, &moved)? } else { Vec::new() };
    Ok(SwappedLocal { components: out.components, styles: out.styles, variables: out.variables, unmatched: out.unmatched, removed })
}

#[cfg(test)]
mod tests;
