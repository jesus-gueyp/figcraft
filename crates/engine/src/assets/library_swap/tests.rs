//! Swapping a library: instances, styles and variables move to the other library's assets of the
//! same names (overrides kept), what has no match stays and is reported, one undo step.

use figcraft_doc::*;
use serde_json::{json, Value};

use crate::library::{is_remote_style, library_of};
use crate::params::id_of;
use crate::Session;

fn ex(s: &mut Session, cmd: &str, p: Value) -> Value {
    match s.execute(cmd, &p) {
        Ok(v) => v,
        Err(e) => panic!("{cmd} {p}: {e}"),
    }
}

fn idv(v: &Value) -> NodeId {
    id_of(&v["id"]).unwrap()
}

/// A scratch directory, removed when dropped.
struct Scratch(std::path::PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A library file at `path` with "Button" (filled `color`, a "Label" text), a "Brand" paint style,
/// a "Theme" collection with an `accent` colour, and `extra` components; returns its id.
fn library(path: &str, color: &str, extra: &[&str]) -> String {
    library_with(path, color, extra, false)
}

/// [`library`], and with `linked` also "Badge", filled by the Brand style, and "Dot", its fill
/// bound to `accent`: components whose own layers link the library's style and variable.
fn library_with(path: &str, color: &str, extra: &[&str], linked: bool) -> String {
    let mut s = Session::new();
    let f = idv(&ex(&mut s, "frame.create", json!({"x": 0, "y": 0, "width": 100, "height": 40, "name": "Button"})));
    ex(&mut s, "text.create", json!({"text": "OK", "x": 10, "y": 10, "parent": f, "props": {"name": "Label"}}));
    ex(&mut s, "node.set", json!({"id": f, "props": {"fill": color}}));
    ex(&mut s, "component.create", json!({"ids": [f]}));
    let r = idv(&ex(&mut s, "shape.rectangle", json!({"x": 0, "y": 100, "width": 10, "height": 10})));
    ex(&mut s, "node.set", json!({"id": r, "props": {"fill": color}}));
    ex(&mut s, "style.create", json!({"type": "paint", "name": "Brand", "from": r}));
    ex(&mut s, "variable.createCollection", json!({"name": "Theme", "modes": ["Light", "Dark"]}));
    ex(&mut s, "variable.create", json!({"collection": "Theme", "name": "accent", "type": "color", "value": color}));
    if linked {
        let badge = idv(&ex(&mut s, "frame.create", json!({"x": 0, "y": 300, "width": 30, "height": 30, "name": "Badge"})));
        ex(&mut s, "style.apply", json!({"ids": [badge], "style": "Brand"}));
        let dot = idv(&ex(&mut s, "frame.create", json!({"x": 50, "y": 300, "width": 30, "height": 30, "name": "Dot"})));
        ex(&mut s, "variable.bind", json!({"ids": [dot], "field": "fill", "variable": "accent"}));
        ex(&mut s, "component.create", json!({"ids": [badge]}));
        ex(&mut s, "component.create", json!({"ids": [dot]}));
        // A Theme variable no other library has, with a value of its own in Dark.
        ex(&mut s, "variable.create", json!({"collection": "Theme", "name": "glow", "type": "color", "value": "#111111"}));
        ex(&mut s, "variable.set", json!({"variable": "glow", "mode": "Dark", "value": "#222222"}));
    }
    for (i, name) in extra.iter().enumerate() {
        let e = idv(&ex(&mut s, "frame.create", json!({"x": 200 + 50 * i, "y": 0, "width": 20, "height": 20, "name": name})));
        ex(&mut s, "component.create", json!({"ids": [e]}));
    }
    let id = ex(&mut s, "library.publish", json!({}))["id"].as_str().unwrap().to_string();
    ex(&mut s, "file.saveAs", json!({"path": path}));
    id
}

fn main_of(s: &Session, inst: NodeId) -> NodeId {
    match s.doc().unwrap().node(inst).unwrap().kind {
        NodeKind::Instance { component, .. } => component,
        _ => panic!("not an instance"),
    }
}

/// A session with libraries A (blue, plus `extra_a` components) and B (green) enabled, files in a
/// scratch directory named by `tag`; returns the directory guard, the session and both library ids.
fn two_libraries(tag: &str, extra_a: &[&str]) -> (Scratch, Session, String, String) {
    two_libraries_with(tag, extra_a, false)
}

/// [`two_libraries`], with A made by [`library_with`] and `linked_a`.
fn two_libraries_with(tag: &str, extra_a: &[&str], linked_a: bool) -> (Scratch, Session, String, String) {
    let dir = Scratch(std::env::temp_dir().join(format!("figcraft-libswap-{tag}-{}", std::process::id())));
    std::fs::create_dir_all(&dir.0).unwrap();
    let (pa, pb) = (dir.0.join("a.figcraft").to_string_lossy().into_owned(), dir.0.join("b.figcraft").to_string_lossy().into_owned());
    let a = library_with(&pa, "#0000ff", extra_a, linked_a);
    let b = library(&pb, "#00ff00", &[]);
    let mut s = Session::new();
    ex(&mut s, "library.add", json!({"path": pa}));
    ex(&mut s, "library.add", json!({"path": pb}));
    (dir, s, a, b)
}

#[test]
fn swap_moves_instances_styles_and_variables_by_name() {
    let (_dir, mut s, a, b) = two_libraries("main", &["Only in A"]);
    let inst = idv(&ex(&mut s, "library.place", json!({"library": a, "component": "Button", "x": 0, "y": 0})));
    let label = s.doc().unwrap().node(inst).unwrap().children[0];
    ex(&mut s, "text.set", json!({"id": label, "characters": "Buy"}));
    let only = idv(&ex(&mut s, "library.place", json!({"library": a, "component": "Only in A", "x": 300, "y": 0})));
    let rect = idv(&ex(&mut s, "shape.rectangle", json!({"x": 0, "y": 200, "width": 10, "height": 10})));
    ex(&mut s, "library.applyStyle", json!({"library": a, "style": "Brand", "ids": [rect]}));
    let dot = idv(&ex(&mut s, "shape.rectangle", json!({"x": 50, "y": 200, "width": 10, "height": 10})));
    ex(&mut s, "library.bindVariable", json!({"library": a, "variable": "accent", "field": "fill", "ids": [dot]}));
    let extended = ex(&mut s, "library.extendCollection", json!({"library": a, "collection": "Theme"}))["id"].clone();
    let before = s.doc().unwrap().clone();

    let r = ex(&mut s, "library.swap", json!({"from": a, "to": b}));
    assert_eq!((r["components"].as_u64(), r["styles"].as_u64(), r["variables"].as_u64()), (Some(1), Some(1), Some(1)), "{r}");
    assert_eq!(r["unmatched"], json!(["component Only in A", "extended collection Theme (extended)"]));
    assert_eq!(r["removed"], false, "Only in A and the extension still use library A");
    let doc = s.doc().unwrap();
    assert_eq!(library_of(doc, main_of(&s, inst)), Some(b.as_str()), "the instance shows B's Button");
    assert_eq!(library_of(doc, main_of(&s, only)), Some(a.as_str()), "no match: still A's");
    let label = doc.node(inst).unwrap().children[0];
    assert_eq!(doc.node(label).unwrap().kind.text().map(|t| t.characters.as_str()), Some("Buy"), "the override stays");
    let fill = |id: NodeId| doc.node(id).unwrap().fills.first().and_then(|p| p.solid_color()).map(|c| c.to_hex()).unwrap_or_default();
    assert_eq!(fill(inst), "00FF00", "B's Button");
    let style = doc.node(rect).unwrap().styles.fill.clone().unwrap();
    assert!(is_remote_style(doc, &style) && doc.libraries.style_import(&style).is_some_and(|r| r.library == b));
    assert_eq!(fill(rect), "00FF00", "the style's paint follows");
    let var = doc.node(dot).unwrap().bound.get("fills/0/color").or_else(|| doc.node(dot).unwrap().bound.values().next()).cloned().unwrap();
    assert!(doc.libraries.variable_import(&var).is_some_and(|r| r.library == b), "bound to B's accent");
    assert!(doc.libraries.styles.iter().all(|r| r.library == b), "A's unused style copy is gone");
    assert!(doc.validate().is_empty(), "{:?}", doc.validate());

    // One undo step brings A back.
    s.undo().unwrap();
    let doc = s.doc().unwrap();
    assert_eq!(library_of(doc, main_of(&s, inst)), Some(a.as_str()));
    assert_eq!(doc.libraries.as_ref(), before.libraries.as_ref());

    // Swapping what has a match for everything removes the old library.
    ex(&mut s, "edit.delete", json!({"ids": [only]}));
    ex(&mut s, "variable.deleteCollection", json!({"collection": extended}));
    let r = ex(&mut s, "library.swap", json!({"from": a, "to": b}));
    assert_eq!((r["unmatched"].as_array().map(Vec::len), &r["removed"]), (Some(0), &json!(true)), "{r}");
    assert!(s.doc().unwrap().libraries.enabled.iter().all(|l| l.id != a));
    // The same library, or one not enabled, is refused.
    assert!(s.execute("library.swap", &json!({"from": b, "to": b})).is_err());
    assert!(s.execute("library.swap", &json!({"from": a, "to": b})).is_err());
}

#[test]
fn stored_variable_ids_keep_library_swap_matches_on_the_real_copies() {
    let dir = Scratch(std::env::temp_dir().join(format!("figcraft-libswap-ids-{}", std::process::id())));
    std::fs::create_dir_all(&dir.0).unwrap();
    let (pa, pb) = (dir.0.join("a.figcraft").to_string_lossy().into_owned(), dir.0.join("b.figcraft").to_string_lossy().into_owned());
    let a = library(&pa, "#0000ff", &[]);
    let b = library(&pb, "#00ff00", &[]);
    let mut s = Session::new();
    let shadow_collection = ex(&mut s, "variable.createCollection", json!({"name": "Shadow"}));
    let shadow = ex(&mut s, "variable.create", json!({"collection": "Shadow", "name": "shadow", "type": "color", "value": "#ff0000"}));
    ex(&mut s, "library.add", json!({"path": pa}));
    ex(&mut s, "library.add", json!({"path": pb}));
    let dot = idv(&ex(&mut s, "shape.rectangle", json!({"x": 0, "y": 0, "width": 10, "height": 10})));
    ex(&mut s, "library.bindVariable", json!({"library": a, "variable": "accent", "field": "fill", "ids": [dot]}));
    ex(&mut s, "library.setVariableMode", json!({"library": a, "collection": "Theme", "mode": "Dark", "ids": [dot]}));
    let doc = s.doc().unwrap();
    let target = doc.libraries.variables[0].local.clone();
    let collection = doc.libraries.collections[0].local.clone();
    ex(&mut s, "variable.update", json!({"variable": shadow["id"], "name": target}));
    ex(&mut s, "variable.renameCollection", json!({"collection": shadow_collection["id"], "name": collection}));
    let result = ex(&mut s, "library.swap", json!({"from": a, "to": b}));
    assert_eq!(result["variables"], 1);
    assert_eq!(result["unmatched"], json!([]));
    let doc = s.doc().unwrap();
    let node = doc.node(dot).unwrap();
    assert_eq!(node.fills[0].solid_color().unwrap().to_hex(), "00FF00");
    assert!(!node.bound.is_empty());
    assert!(!node.var_modes.is_empty());
    assert!(node.bound.values().all(|v| doc.libraries.variable_import(v).is_some_and(|r| r.library == b)));
    assert!(node.var_modes.keys().all(|c| doc.libraries.collection_import(c).is_some_and(|r| r.library == b)));
}

/// A local colour calculation reading a library variable moves to the other library's variable of
/// the same name, as a binding does.
#[test]
fn swap_repoints_colour_calculations() {
    let (_dir, mut s, a, b) = two_libraries("calc", &[]);
    let accent = ex(&mut s, "library.importVariable", json!({"library": a, "variable": "accent"}))["variable"].clone();
    ex(&mut s, "variable.createCollection", json!({"name": "App"}));
    ex(
        &mut s,
        "variable.create",
        json!({"collection": "App", "name": "veil", "type": "color", "value": {"alpha": {"variable": accent, "opacity": 0.5}}}),
    );
    let wash = json!({"mix": {"from": {"variable": accent}, "to": {"literal": "#ffffff"}, "t": 0.5}});
    ex(&mut s, "variable.create", json!({"collection": "App", "name": "wash", "type": "color", "value": wash}));

    let r = ex(&mut s, "library.swap", json!({"from": a, "to": b}));
    assert_eq!(r["variables"].as_u64(), Some(1), "{r}");
    let doc = s.doc().unwrap();
    let vars = &doc.variables;
    let shown = |name: &str| match vars.resolve(&vars.get(name).unwrap().id, &Default::default()) {
        Some(VariableValue::Color(c)) => c.to_css_hex(),
        other => panic!("{name}: {other:?}"),
    };
    assert_eq!((shown("veil"), shown("wash")), ("#00FF0080".to_string(), "#80FF80".to_string()));
    let reads: Vec<&VariableId> = ["veil", "wash"].iter().flat_map(|n| vars.get(n).unwrap().values.values()).flat_map(|v| v.references()).collect();
    assert!(reads.iter().all(|r| doc.libraries.variable_import(r).is_some_and(|i| i.library == b)), "{reads:?}");
}

/// Copies of A nothing uses (a component imported but not placed, a variable imported but not
/// bound) go with the swap, as they did; the result now names them (#2569). A copy the swap moves
/// to B isn't among them.
#[test]
fn swap_lists_the_unused_copies_it_removes() {
    let (_dir, mut s, a, b) = two_libraries("unused", &["Only in A"]);
    let placed = idv(&ex(&mut s, "library.place", json!({"library": a, "component": "Button", "x": 0, "y": 0})));
    let only = id_of(&ex(&mut s, "library.import", json!({"library": a, "component": "Only in A"}))["component"]).unwrap();
    ex(&mut s, "library.importVariable", json!({"library": a, "variable": "accent"}));

    let r = ex(&mut s, "library.swap", json!({"from": a, "to": b}));
    assert_eq!(r["dropped"], json!(["component Only in A", "variable Theme/accent", "collection Theme"]), "{r}");
    assert_eq!((r["components"].as_u64(), r["variables"].as_u64(), &r["unmatched"]), (Some(1), Some(0), &json!([])), "{r}");
    assert_eq!(r["removed"], true, "{r}");
    let doc = s.doc().unwrap();
    assert!(!doc.contains(only), "the dropped copy is gone");
    assert_eq!(library_of(doc, main_of(&s, placed)), Some(b.as_str()), "the placed Button moved, so it isn't listed");
    assert!(doc.variables.variables.is_empty() && doc.variables.collections.is_empty(), "{:?}", doc.variables);

    // One undo step brings them back.
    s.undo().unwrap();
    let doc = s.doc().unwrap();
    assert!(doc.contains(only) && library_of(doc, only) == Some(a.as_str()));
    assert_eq!(doc.variables.variables.len(), 1);

    // A deleted instance leaves its copy unused, so it is listed too; a placed copy B has no match
    // for stays and is listed as unmatched.
    ex(&mut s, "edit.delete", json!({"ids": [placed]}));
    let kept = idv(&ex(&mut s, "library.place", json!({"library": a, "component": "Only in A", "x": 0, "y": 0})));
    let r = ex(&mut s, "library.swap", json!({"from": a, "to": b}));
    assert_eq!(r["dropped"], json!(["component Button", "variable Theme/accent", "collection Theme"]), "{r}");
    assert_eq!((&r["unmatched"], &r["removed"]), (&json!(["component Only in A"]), &json!(false)), "{r}");
    assert_eq!(library_of(s.doc().unwrap(), main_of(&s, kept)), Some(a.as_str()));
}

/// A component B has no match for stays on A, but the Brand style and `accent` variable its own
/// layers link do have matches (#2568). The swap re-points them in A's read-only copy as on the
/// placed instances, so an instance placed after the swap looks like the ones placed before it,
/// and A's style and variable copies nothing links any more go.
#[test]
fn swap_repoints_the_styles_and_variables_of_component_copies_it_keeps() {
    let (_dir, mut s, a, b) = two_libraries_with("copies", &[], true);
    let badge = idv(&ex(&mut s, "library.place", json!({"library": a, "component": "Badge", "x": 0, "y": 0})));
    let dot = idv(&ex(&mut s, "library.place", json!({"library": a, "component": "Dot", "x": 100, "y": 0})));
    let fill = |s: &Session, id: NodeId| s.doc().unwrap().node(id).unwrap().fills[0].solid_color().unwrap().to_hex();
    assert_eq!((fill(&s, badge), fill(&s, dot)), ("0000FF".to_string(), "0000FF".to_string()));

    let r = ex(&mut s, "library.swap", json!({"from": a, "to": b}));
    assert_eq!((r["components"].as_u64(), r["styles"].as_u64(), r["variables"].as_u64()), (Some(0), Some(1), Some(1)), "{r}");
    assert_eq!(r["unmatched"], json!(["component Badge", "component Dot"]), "{r}");
    let (badge_main, dot_main) = (main_of(&s, badge), main_of(&s, dot));
    let doc = s.doc().unwrap();
    assert_eq!((library_of(doc, badge_main), library_of(doc, dot_main)), (Some(a.as_str()), Some(a.as_str())), "no match: still A's");
    // The copies link B's style and variable, as the instances do.
    for (id, what) in [(badge_main, "the Badge copy"), (badge, "the Badge instance")] {
        let style = doc.node(id).unwrap().styles.fill.clone().unwrap_or_default();
        assert!(doc.libraries.style_import(&style).is_some_and(|i| i.library == b), "{what} links {style}");
    }
    for (id, what) in [(dot_main, "the Dot copy"), (dot, "the Dot instance")] {
        let bound = doc.node(id).unwrap().bound.get("fill").cloned().unwrap_or_default();
        assert!(doc.libraries.variable_import(&bound).is_some_and(|i| i.library == b), "{what} binds {bound}");
    }
    assert!(doc.libraries.styles.iter().all(|i| i.library == b), "A's Brand copy is linked by nothing: {:?}", doc.libraries.styles);
    assert!(doc.libraries.variables.iter().all(|i| i.library == b), "A's accent copy is bound by nothing: {:?}", doc.libraries.variables);
    assert!(doc.validate().is_empty(), "{:?}", doc.validate());

    // Instances placed after the swap show B's colours, as those placed before it.
    let late_badge = idv(&ex(&mut s, "instance.create", json!({"component": badge_main, "x": 0, "y": 100})));
    let late_dot = idv(&ex(&mut s, "instance.create", json!({"component": dot_main, "x": 100, "y": 100})));
    let shown: Vec<String> = [badge, dot, late_badge, late_dot].iter().map(|i| fill(&s, *i)).collect();
    assert_eq!(shown, ["00FF00"; 4]);

    // One undo of each instance and the swap puts the copies back on A's style and variable.
    s.undo().unwrap();
    s.undo().unwrap();
    s.undo().unwrap();
    let doc = s.doc().unwrap();
    let style = doc.node(badge_main).unwrap().styles.fill.clone().unwrap_or_default();
    assert!(doc.libraries.style_import(&style).is_some_and(|i| i.library == a), "{style}");
    let bound = doc.node(dot_main).unwrap().bound.get("fill").cloned().unwrap_or_default();
    assert!(doc.libraries.variable_import(&bound).is_some_and(|i| i.library == a), "{bound}");
    assert_eq!((fill(&s, badge), fill(&s, dot)), ("0000FF".to_string(), "0000FF".to_string()));
}

/// A frame choosing A's Theme mode Dark holds a layer bound to `accent` (B has it) and one bound
/// to `glow` (only A has it). The swap gives the frame B's Dark for `accent` and keeps A's Dark for
/// `glow`, which stays on A, so it doesn't fall back to Light.
#[test]
fn swap_keeps_the_mode_of_a_collection_that_still_has_a_variable_on_the_old_library() {
    let (_dir, mut s, a, b) = two_libraries_with("modes", &[], true);
    let frame = idv(&ex(&mut s, "frame.create", json!({"x": 0, "y": 0, "width": 100, "height": 100})));
    let rect = |s: &mut Session, x: f64| idv(&ex(s, "shape.rectangle", json!({"x": x, "y": 0, "width": 10, "height": 10, "parent": frame})));
    let (accent, glow) = (rect(&mut s, 0.0), rect(&mut s, 20.0));
    ex(&mut s, "library.bindVariable", json!({"library": a, "variable": "accent", "field": "fill", "ids": [accent]}));
    ex(&mut s, "library.bindVariable", json!({"library": a, "variable": "glow", "field": "fill", "ids": [glow]}));
    ex(&mut s, "library.setVariableMode", json!({"library": a, "collection": "Theme", "mode": "Dark", "ids": [frame]}));
    let fill = |s: &Session, id: NodeId| s.doc().unwrap().node(id).unwrap().fills[0].solid_color().unwrap().to_hex();
    assert_eq!(fill(&s, glow), "222222", "Dark before the swap");

    let r = ex(&mut s, "library.swap", json!({"from": a, "to": b}));
    assert_eq!((r["variables"].as_u64(), &r["unmatched"]), (Some(1), &json!(["variable Theme/glow"])), "{r}");
    let doc = s.doc().unwrap();
    let modes = &doc.node(frame).unwrap().var_modes;
    let lib = |c: &str| doc.libraries.collection_import(c).map(|r| r.library.clone());
    let mut owners: Vec<Option<String>> = modes.keys().map(|c| lib(c)).collect();
    owners.sort();
    let mut expected = vec![Some(a.clone()), Some(b.clone())];
    expected.sort();
    assert_eq!(owners, expected, "B's Theme mode, and A's kept: {modes:?}");
    assert_eq!((fill(&s, accent), fill(&s, glow)), ("00FF00".to_string(), "222222".to_string()), "glow stays on A's Dark");

    // A mode chosen of B's Theme since wins over A's Dark moved onto it by a second swap.
    ex(&mut s, "library.setVariableMode", json!({"library": b, "collection": "Theme", "mode": "Light", "ids": [frame]}));
    ex(&mut s, "library.swap", json!({"from": a, "to": b}));
    assert_eq!(fill(&s, accent), "00FF00", "B's Light kept");
    let doc = s.doc().unwrap();
    let b_mode = doc
        .node(frame)
        .unwrap()
        .var_modes
        .iter()
        .find(|(c, _)| doc.libraries.collection_import(c).is_some_and(|r| r.library == b))
        .map(|(c, m)| (c.clone(), m.clone()));
    let (b_coll, mode) = b_mode.unwrap();
    assert_eq!(doc.variables.collection_by_id(&b_coll).and_then(|c| c.mode_by_id(&mode)).map(|m| m.name.as_str()), Some("Light"));

    // With nothing left on A's Theme, its mode goes with it.
    ex(&mut s, "edit.delete", json!({"ids": [glow]}));
    ex(&mut s, "library.swap", json!({"from": a, "to": b}));
    let doc = s.doc().unwrap();
    assert!(doc.node(frame).unwrap().var_modes.keys().all(|c| doc.libraries.collection_import(c).is_some_and(|r| r.library == b)));
}

// ---- library.swapLocal: local assets re-pointed to the library copies of the same ids or names.

/// A local "Button" component (a "Label" text), "Brand" paint style and "Theme" collection (modes
/// Light, Dark) with an `accent` colour: what [`library`] publishes, under this file's own ids.
/// Returns the Button's main.
fn basics(s: &mut Session) -> NodeId {
    let f = idv(&ex(s, "frame.create", json!({"x": 0, "y": 0, "width": 100, "height": 40, "name": "Button"})));
    ex(s, "text.create", json!({"text": "OK", "x": 10, "y": 10, "parent": f, "props": {"name": "Label"}}));
    let button = idv(&ex(s, "component.create", json!({"ids": [f]})));
    let r = idv(&ex(s, "shape.rectangle", json!({"x": 0, "y": 100, "width": 10, "height": 10})));
    ex(s, "node.set", json!({"id": r, "props": {"fill": "#0000ff"}}));
    ex(s, "style.create", json!({"type": "paint", "name": "Brand", "from": r}));
    ex(s, "variable.createCollection", json!({"name": "Theme", "modes": ["Light", "Dark"]}));
    ex(s, "variable.create", json!({"collection": "Theme", "name": "accent", "type": "color", "value": "#0000ff"}));
    button
}

/// A session holding [`basics`] and what `build` adds, and a library that is a copy of that file
/// (after `trim`) published and enabled here: its asset keys equal the local ids. Returns the
/// directory guard, the session, the library id and the Button's main.
fn local_library(tag: &str, build: impl FnOnce(&mut Session), trim: impl FnOnce(&mut Session)) -> (Scratch, Session, String, NodeId) {
    let (dir, s, _, lib, button) = local_library_open(tag, build, trim);
    (dir, s, lib, button)
}

/// [`local_library`], and the library file's own session too (saved at its path), to change and
/// publish again.
fn local_library_open(tag: &str, build: impl FnOnce(&mut Session), trim: impl FnOnce(&mut Session)) -> (Scratch, Session, Session, String, NodeId) {
    let dir = Scratch(std::env::temp_dir().join(format!("figcraft-swaplocal-{tag}-{}", std::process::id())));
    std::fs::create_dir_all(&dir.0).unwrap();
    let (pa, pb) = (dir.0.join("a.figcraft").to_string_lossy().into_owned(), dir.0.join("lib.figcraft").to_string_lossy().into_owned());
    let mut s = Session::new();
    let button = basics(&mut s);
    build(&mut s);
    ex(&mut s, "file.saveAs", json!({"path": pa}));
    let mut l = Session::new();
    ex(&mut l, "file.open", json!({"path": pa}));
    trim(&mut l);
    let lib = ex(&mut l, "library.publish", json!({}))["id"].as_str().unwrap().to_string();
    ex(&mut l, "file.saveAs", json!({"path": pb}));
    ex(&mut s, "library.add", json!({"path": pb}));
    (dir, s, l, lib, button)
}

/// The first layer of `kind` in the document, by `pick`.
fn find(s: &Session, pick: impl Fn(&Node) -> bool) -> NodeId {
    s.doc().unwrap().nodes().find(|n| pick(n)).map(|n| n.id).expect("no such layer")
}

/// A frame named `name` at `y`, with its fill, as a main component (or a set's variant source).
fn frame_main(s: &mut Session, name: &str, y: u32) -> NodeId {
    let f = idv(&ex(s, "frame.create", json!({"x": 0, "y": y, "width": 30, "height": 30, "name": name})));
    idv(&ex(s, "component.create", json!({"ids": [f]})))
}

fn instance_of(s: &mut Session, component: NodeId, parent: Option<NodeId>, y: u32) -> NodeId {
    let mut p = json!({"component": component, "x": 0, "y": y});
    if let Some(parent) = parent {
        p["parent"] = json!(parent);
    }
    idv(&ex(s, "instance.create", p))
}

#[test]
fn swap_local_repoints_local_usage_to_the_library_copies_by_name() {
    let (_dir, mut s, lib, button) = local_library("id", |_| {}, |_| {});
    let inst = instance_of(&mut s, button, None, 200);
    let rect = idv(&ex(&mut s, "shape.rectangle", json!({"x": 0, "y": 300, "width": 10, "height": 10})));
    ex(&mut s, "style.apply", json!({"ids": [rect], "style": "Brand"}));
    let dot = idv(&ex(&mut s, "shape.rectangle", json!({"x": 50, "y": 300, "width": 10, "height": 10})));
    ex(&mut s, "variable.bind", json!({"ids": [dot], "field": "fill", "variable": "accent"}));
    let (local_style, local_var) = {
        let doc = s.doc().unwrap();
        (doc.node(rect).unwrap().styles.fill.clone().unwrap(), doc.node(dot).unwrap().bound.values().next().cloned().unwrap())
    };
    let before = s.doc().unwrap().libraries.clone();

    let r = ex(&mut s, "library.swapLocal", json!({"to": lib, "match": "name"}));
    assert_eq!((r["components"].as_u64(), r["styles"].as_u64(), r["variables"].as_u64()), (Some(1), Some(1), Some(1)), "{r}");
    assert_eq!((&r["unmatched"], &r["removed"]), (&json!([]), &json!([])), "{r}");
    let doc = s.doc().unwrap();
    assert_eq!(library_of(doc, main_of(&s, inst)), Some(lib.as_str()), "the instance shows the library's Button");
    assert!(doc.contains(button), "the local main stays without removeLocal");
    let style = doc.node(rect).unwrap().styles.fill.clone().unwrap();
    assert_ne!(style, local_style);
    assert!(is_remote_style(doc, &style) && doc.libraries.style_import(&style).is_some_and(|i| i.library == lib));
    let var = doc.node(dot).unwrap().bound.values().next().cloned().unwrap();
    assert_ne!(var, local_var);
    assert!(doc.libraries.variable_import(&var).is_some_and(|i| i.library == lib), "bound to the library's accent");
    assert!(doc.validate().is_empty(), "{:?}", doc.validate());

    // One undo step brings the local usage back.
    s.undo().unwrap();
    let doc = s.doc().unwrap();
    assert_eq!(main_of(&s, inst), button);
    assert_eq!(doc.node(rect).unwrap().styles.fill.as_deref(), Some(local_style.as_str()));
    assert_eq!(doc.node(dot).unwrap().bound.values().next(), Some(&local_var));
    assert_eq!(doc.libraries, before);
}

#[test]
fn swap_local_matches_by_name_when_the_ids_differ() {
    let dir = Scratch(std::env::temp_dir().join(format!("figcraft-swaplocal-name-{}", std::process::id())));
    std::fs::create_dir_all(&dir.0).unwrap();
    let path = dir.0.join("lib.figcraft").to_string_lossy().into_owned();
    let lib = library(&path, "#00ff00", &[]);
    let mut s = Session::new();
    // Layers first, so the local ids are not the library's.
    for i in 0..6 {
        ex(&mut s, "shape.rectangle", json!({"x": 400 + 20 * i, "y": 0, "width": 5, "height": 5}));
    }
    let button = basics(&mut s);
    ex(&mut s, "library.add", json!({"path": path}));
    let inst = instance_of(&mut s, button, None, 200);

    let r = ex(&mut s, "library.swapLocal", json!({"to": lib}));
    assert_eq!(r["components"].as_u64(), Some(0), "by id, the Button has no counterpart: {r}");
    // Style and variable ids are counters, not layer ids: the same ones, so adopted by id.
    assert_eq!((r["styles"].as_u64(), r["variables"].as_u64()), (Some(1), Some(1)), "{r}");
    // The file's Brand is blue and the library's green: adopted, but as an update to take.
    let libs = &s.doc().unwrap().libraries;
    assert_eq!((libs.styles.iter().map(|x| x.version).collect::<Vec<_>>(), libs.variables.len()), (vec![0], 1));
    assert_eq!(r["unmatched"].as_array().map(|a| a.contains(&json!("component Button"))), Some(true), "{r}");
    assert_eq!(main_of(&s, inst), button);

    let r = ex(&mut s, "library.swapLocal", json!({"to": lib, "match": "name"}));
    // The style and variable were adopted by the first call: only the Button is left to move.
    assert_eq!((r["components"].as_u64(), r["styles"].as_u64(), r["variables"].as_u64()), (Some(1), Some(0), Some(0)), "{r}");
    assert_eq!(r["unmatched"], json!([]), "{r}");
    let doc = s.doc().unwrap();
    assert_eq!(library_of(doc, main_of(&s, inst)), Some(lib.as_str()));
    assert!(s.doc().unwrap().validate().is_empty());
}

/// A nested instance in a local main B has no counterpart for stays local, but what it nests does
/// have one: the layer inside the main and the one inside its instances show the library's copy.
#[test]
fn swap_local_repoints_instances_nested_in_unmatched_mains() {
    let (_dir, mut s, lib, button) = local_library("nested", |_| {}, |_| {});
    let card = idv(&ex(&mut s, "frame.create", json!({"x": 0, "y": 400, "width": 200, "height": 100, "name": "Card"})));
    let nested = instance_of(&mut s, button, Some(card), 410);
    let card_main = idv(&ex(&mut s, "component.create", json!({"ids": [card]})));
    let card_inst = instance_of(&mut s, card_main, None, 600);
    let inner = s.doc().unwrap().node(card_inst).unwrap().children[0];
    assert_eq!(main_of(&s, inner), button, "the instance's layer shows the local Button");

    let r = ex(&mut s, "library.swapLocal", json!({"to": lib}));
    assert_eq!(r["unmatched"], json!(["component Card"]), "{r}");
    let doc = s.doc().unwrap();
    assert_eq!(library_of(doc, main_of(&s, nested)), Some(lib.as_str()), "inside the local main");
    let inner = doc.node(card_inst).unwrap().children[0];
    assert_eq!(library_of(doc, main_of(&s, inner)), Some(lib.as_str()), "inside the instance of the main");
    assert_eq!(main_of(&s, card_inst), card_main, "the unmatched main stays");
    assert!(doc.validate().is_empty(), "{:?}", doc.validate());
}

/// An instance swap property's default and preferred values, and the value an instance holds,
/// name the library's copy.
#[test]
fn swap_local_remaps_instance_swap_properties() {
    let (_dir, mut s, lib, button) = local_library("props", |_| {}, |_| {});
    let host = idv(&ex(&mut s, "frame.create", json!({"x": 0, "y": 400, "width": 200, "height": 100, "name": "Host"})));
    let icon = instance_of(&mut s, button, Some(host), 410);
    let host_main = idv(&ex(&mut s, "component.create", json!({"ids": [host]})));
    ex(&mut s, "component.addProperty", json!({"id": host_main, "name": "icon", "type": "instanceSwap", "layer": icon, "preferred": [button]}));
    let host_inst = instance_of(&mut s, host_main, None, 600);
    let swap_def = |s: &Session| match &s.doc().unwrap().node(host_main).unwrap().kind {
        NodeKind::Component { props, .. } => props
            .iter()
            .find_map(|(k, d)| match d {
                PropDef::InstanceSwap { default, preferred } => Some((k.clone(), *default, preferred.clone())),
                _ => None,
            })
            .expect("an instance swap property"),
        _ => panic!("not a component"),
    };
    let (key, default, preferred) = swap_def(&s);
    assert_eq!((default, preferred), (button, vec![button]));
    let held = |s: &Session| match &s.doc().unwrap().node(host_inst).unwrap().kind {
        NodeKind::Instance { props, .. } => props.get(&key).and_then(id_of),
        _ => None,
    };
    assert_eq!(held(&s), Some(button));
    let placed = instance_of(&mut s, button, None, 800);

    ex(&mut s, "library.swapLocal", json!({"to": lib}));
    let copy = main_of(&s, placed);
    let doc = s.doc().unwrap();
    assert_eq!(library_of(doc, copy), Some(lib.as_str()));
    let (_, default, preferred) = swap_def(&s);
    assert_eq!((default, preferred), (copy, vec![copy]), "the definition names the library's copy");
    assert_eq!(held(&s), Some(copy), "so does the value the instance holds");
}

/// An instance nested in an instance of a local main, swapped there to another matched local main,
/// shows that main's library copy afterwards: the override is kept, not reverted to the source
/// layer's main.
#[test]
fn swap_local_keeps_a_nested_instance_swap_override() {
    let (_dir, mut s, lib, button) = local_library(
        "nested-swap",
        |s| {
            frame_main(s, "Second", 400);
        },
        |_| {},
    );
    let second = find(&s, |n| n.name == "Second" && matches!(n.kind, NodeKind::Component { .. }));
    let card = idv(&ex(&mut s, "frame.create", json!({"x": 0, "y": 500, "width": 200, "height": 100, "name": "Card"})));
    instance_of(&mut s, button, Some(card), 510);
    let card_main = idv(&ex(&mut s, "component.create", json!({"ids": [card]})));
    let card_inst = instance_of(&mut s, card_main, None, 700);
    let inner = s.doc().unwrap().node(card_inst).unwrap().children[0];
    ex(&mut s, "instance.swap", json!({"ids": [inner], "component": second}));
    let inner = s.doc().unwrap().node(card_inst).unwrap().children[0];
    assert_eq!(main_of(&s, inner), second, "the override swapped the nested layer to Second");

    ex(&mut s, "library.swapLocal", json!({"to": lib}));
    let doc = s.doc().unwrap();
    let inner = doc.node(card_inst).unwrap().children[0];
    let shown = main_of(&s, inner);
    assert_eq!(library_of(doc, shown), Some(lib.as_str()), "the library's copy");
    assert_eq!(doc.node(shown).unwrap().name, "Second", "of the swapped-in main, not the source layer's Button");
    assert!(doc.validate().is_empty(), "{:?}", doc.validate());
}

/// A layer's style link, variable binding and explicit mode follow to the library's copies.
#[test]
fn swap_local_repoints_styles_bindings_and_modes() {
    let (_dir, mut s, lib, _button) = local_library("links", |_| {}, |_| {});
    let frame = idv(&ex(&mut s, "frame.create", json!({"x": 0, "y": 400, "width": 100, "height": 100})));
    let styled = idv(&ex(&mut s, "shape.rectangle", json!({"x": 0, "y": 0, "width": 10, "height": 10, "parent": frame})));
    ex(&mut s, "style.apply", json!({"ids": [styled], "style": "Brand"}));
    let bound = idv(&ex(&mut s, "shape.rectangle", json!({"x": 20, "y": 0, "width": 10, "height": 10, "parent": frame})));
    ex(&mut s, "variable.bind", json!({"ids": [bound], "field": "fill", "variable": "accent"}));
    ex(&mut s, "variable.setMode", json!({"ids": [frame], "collection": "Theme", "mode": "Dark"}));

    ex(&mut s, "library.swapLocal", json!({"to": lib}));
    let doc = s.doc().unwrap();
    let style = doc.node(styled).unwrap().styles.fill.clone().unwrap();
    assert!(doc.libraries.style_import(&style).is_some_and(|i| i.library == lib), "{style}");
    let var = doc.node(bound).unwrap().bound.values().next().cloned().unwrap();
    assert!(doc.libraries.variable_import(&var).is_some_and(|i| i.library == lib), "{var}");
    let modes = &doc.node(frame).unwrap().var_modes;
    assert_eq!(modes.len(), 1, "{modes:?}");
    let (coll, mode) = modes.iter().next().unwrap();
    assert!(doc.libraries.collection_import(coll).is_some_and(|i| i.library == lib), "the library's Theme");
    assert_eq!(doc.variables.collection_by_id(coll).and_then(|c| c.mode_by_id(mode)).map(|m| m.name.as_str()), Some("Dark"));
}

/// What the library has no counterpart for is listed, all of it (used or not), and left alone.
#[test]
fn swap_local_lists_what_has_no_counterpart_and_leaves_it() {
    let (_dir, mut s, lib, _button) = local_library("unmatched", |_| {}, |_| {});
    let only = frame_main(&mut s, "Local only", 400);
    let only_inst = instance_of(&mut s, only, None, 500);
    let r = idv(&ex(&mut s, "shape.rectangle", json!({"x": 0, "y": 600, "width": 10, "height": 10})));
    ex(&mut s, "node.set", json!({"id": r, "props": {"fill": "#123456"}}));
    ex(&mut s, "style.create", json!({"type": "paint", "name": "Mine", "from": r}));
    ex(&mut s, "variable.createCollection", json!({"name": "Local"}));
    ex(&mut s, "variable.create", json!({"collection": "Local", "name": "x", "type": "color", "value": "#654321"}));
    ex(&mut s, "variable.create", json!({"collection": "Theme", "name": "extra", "type": "color", "value": "#111111"}));
    let before = s.doc().unwrap().clone();

    let res = ex(&mut s, "library.swapLocal", json!({"to": lib}));
    let mut unmatched: Vec<String> = res["unmatched"].as_array().unwrap().iter().filter_map(|v| v.as_str().map(String::from)).collect();
    unmatched.sort();
    assert_eq!(unmatched, ["collection Local", "component Local only", "style Mine", "variable Local/x", "variable Theme/extra"], "{res}");
    assert_eq!((res["components"].as_u64(), res["styles"].as_u64(), res["variables"].as_u64()), (Some(1), Some(1), Some(1)), "{res}");
    let doc = s.doc().unwrap();
    assert_eq!(main_of(&s, only_inst), only, "the unmatched main is untouched");
    assert!(doc.style("Mine").is_some() || doc.styles.iter().any(|st| st.name == "Mine"));
    assert!(doc.variables.get("x").is_some() && doc.variables.get("extra").is_some());
    assert_eq!(doc.node(only), before.node(only));
}

/// removeLocal deletes the matched locals nothing references any more, only those: a set with a
/// variant the library lacks keeps the instance on it, so it stays.
#[test]
fn swap_local_remove_local_deletes_only_unreferenced_matched_assets() {
    let build = |s: &mut Session| {
        let a = idv(&ex(s, "frame.create", json!({"x": 0, "y": 700, "width": 30, "height": 30, "name": "A"})));
        let b = idv(&ex(s, "frame.create", json!({"x": 100, "y": 700, "width": 30, "height": 30, "name": "B"})));
        ex(s, "component.createSet", json!({"ids": [a, b]}));
    };
    let set_of = |s: &Session| find(s, |n| matches!(n.kind, NodeKind::ComponentSet { .. }));
    // The library's copy of the file lacks the second variant.
    let trim = |l: &mut Session| {
        let set = find(l, |n| matches!(n.kind, NodeKind::ComponentSet { .. }));
        let second = l.doc().unwrap().node(set).unwrap().children[1];
        ex(l, "edit.delete", json!({"ids": [second]}));
    };
    let (_dir, mut s, lib, button) = local_library("remove", build, trim);
    let set = set_of(&s);
    let [va, vb] = s.doc().unwrap().node(set).unwrap().children[..] else { panic!("two variants") };
    let vb_name = s.doc().unwrap().node(vb).unwrap().name.clone();
    let (ia, ib) = (instance_of(&mut s, va, None, 800), instance_of(&mut s, vb, None, 900));
    let inst = instance_of(&mut s, button, None, 1000);
    let only = frame_main(&mut s, "Local only", 1100);
    let r = idv(&ex(&mut s, "shape.rectangle", json!({"x": 0, "y": 1200, "width": 10, "height": 10})));
    ex(&mut s, "node.set", json!({"id": r, "props": {"fill": "#123456"}}));
    ex(&mut s, "style.create", json!({"type": "paint", "name": "Mine", "from": r}));
    // Matched assets other things still read: a styled layer, a bound layer, and a local variable
    // (in a collection the library lacks) aliasing accent. All are re-pointed, so none may dangle.
    let styled = idv(&ex(&mut s, "shape.rectangle", json!({"x": 0, "y": 1300, "width": 10, "height": 10})));
    ex(&mut s, "style.apply", json!({"ids": [styled], "style": "Brand"}));
    let bound = idv(&ex(&mut s, "shape.rectangle", json!({"x": 20, "y": 1300, "width": 10, "height": 10})));
    ex(&mut s, "variable.bind", json!({"ids": [bound], "field": "fill", "variable": "accent"}));
    ex(&mut s, "variable.createCollection", json!({"name": "Local"}));
    ex(&mut s, "variable.create", json!({"collection": "Local", "name": "link", "type": "color", "value": {"alias": "accent"}}));

    // Without removeLocal nothing is deleted.
    let res = ex(&mut s, "library.swapLocal", json!({"to": lib, "match": "name"}));
    assert_eq!(res["removed"], json!([]), "{res}");
    assert!(
        s.doc().unwrap().contains(button)
            && s.doc().unwrap().styles.iter().any(|st| st.name == "Brand" && !is_remote_style(s.doc().unwrap(), &st.id))
    );
    s.undo().unwrap();

    let res = ex(&mut s, "library.swapLocal", json!({"to": lib, "match": "name", "removeLocal": true}));
    assert_eq!(res["removed"], json!(["component Button", "style Brand", "variable Theme/accent", "collection Theme"]), "{res}");
    assert_eq!(
        res["unmatched"],
        json!(["component Local only", format!("variant {vb_name}"), "style Mine", "variable Local/link", "collection Local"]),
        "{res}"
    );
    let doc = s.doc().unwrap();
    // The library's copies carry the same names: the local ones are the ones left unlinked to it.
    assert!(!doc.contains(button));
    assert!(doc.styles.iter().filter(|st| st.name == "Brand").all(|st| is_remote_style(doc, &st.id)), "the local Brand is gone");
    assert!(doc.variables.variables.iter().filter(|v| v.name == "accent").all(|v| doc.libraries.variable_import(&v.id).is_some()), "so is accent");
    assert!(doc.variables.collections.iter().all(|c| c.name != "Theme" || doc.libraries.collection_import(&c.id).is_some()));
    assert_eq!(library_of(doc, main_of(&s, inst)), Some(lib.as_str()));
    assert_eq!(library_of(doc, main_of(&s, ia)), Some(lib.as_str()), "the first variant moved");
    assert_eq!(main_of(&s, ib), vb, "the second stays on the local one");
    assert!(doc.contains(set) && doc.contains(va) && doc.contains(vb), "the set is still referenced");
    assert!(doc.contains(only) && doc.styles.iter().any(|st| st.name == "Mine"), "unmatched assets stay");
    // What still reads a removed local asset was re-pointed to the library's copy: nothing dangles.
    let style = doc.node(styled).unwrap().styles.fill.clone().unwrap();
    assert!(doc.style(&style).is_some() && doc.libraries.style_import(&style).is_some_and(|i| i.library == lib), "{style}");
    let var = doc.node(bound).unwrap().bound.values().next().cloned().unwrap();
    assert!(doc.variables.get_by_id(&var).is_some() && doc.libraries.variable_import(&var).is_some_and(|i| i.library == lib), "{var}");
    for v in &doc.variables.variables {
        for r in v.values.values().flat_map(|x| x.references()) {
            assert!(doc.variables.get_by_id(r).is_some(), "{} reads the removed variable {r}", v.name);
        }
    }
    for n in doc.nodes() {
        assert!(n.bound.values().all(|v| doc.variables.get_by_id(v).is_some()), "{} binds a removed variable", n.name);
        assert!(crate::library::style_links(n).all(|st| doc.style(st).is_some()), "{} links a removed style", n.name);
    }
    assert!(doc.validate().is_empty(), "{:?}", doc.validate());
}

#[test]
fn swap_local_refuses_a_bad_match_and_an_unknown_library() {
    let (_dir, mut s, lib, _button) = local_library("bad", |_| {}, |_| {});
    assert!(s.execute("library.swapLocal", &json!({"to": lib, "match": "fuzzy"})).is_err());
    // Present but not a string: refused, not read as the default.
    for bad in [json!(5), json!(true), json!(["name"]), json!({"by": "name"})] {
        let e = s.execute("library.swapLocal", &json!({"to": lib, "match": bad})).expect_err("a non-string match is refused");
        assert!(e.to_string().contains("match"), "{bad}: {e}");
    }
    assert!(s.execute("library.swapLocal", &json!({"to": "no such library"})).is_err());
    assert!(s.execute("library.swapLocal", &json!({})).is_err());
    assert!(s.execute("library.swapLocal", &json!({"to": lib, "match": "id", "removeLocal": false})).is_ok());
}

// ---- library.swapLocal match "id": the matched local assets are adopted in place.

/// The layers of `roots`' subtrees, each serialized whole: what must not change when a main moves.
fn snapshot(s: &Session, roots: &[NodeId]) -> Vec<String> {
    let doc = s.doc().unwrap();
    roots.iter().flat_map(|r| doc.subtree(*r)).map(|i| serde_json::to_string(doc.node(i).unwrap()).unwrap()).collect()
}

/// "Second" and a "Card" holding an instance of the Button ("Icon") and a "Dot" rectangle, with a
/// boolean property bound to the Dot's visibility and an instance swap property on the Icon.
fn adopt_build(s: &mut Session) {
    let second = frame_main(s, "Second", 400);
    let button = find(s, |n| n.name == "Button" && matches!(n.kind, NodeKind::Component { .. }));
    let card = idv(&ex(s, "frame.create", json!({"x": 0, "y": 500, "width": 200, "height": 100, "name": "Card"})));
    let icon = instance_of(s, button, Some(card), 510);
    ex(s, "node.set", json!({"id": icon, "props": {"name": "Icon"}}));
    let dot = idv(&ex(s, "shape.rectangle", json!({"x": 100, "y": 510, "width": 10, "height": 10, "parent": card, "props": {"name": "Dot"}})));
    let card_main = idv(&ex(s, "component.create", json!({"ids": [card]})));
    ex(s, "component.addProperty", json!({"id": card_main, "name": "showDot", "type": "boolean", "layer": dot}));
    ex(s, "component.addProperty", json!({"id": card_main, "name": "icon", "type": "instanceSwap", "layer": icon, "preferred": [second]}));
}

/// The adopt scenario in a session: instances of Button, Card (overridden three ways) and Second.
/// Returns them with the Card's main and the Second main.
fn adopt_instances(s: &mut Session, button: NodeId) -> ([NodeId; 3], NodeId, NodeId) {
    let card_main = find(s, |n| n.name == "Card" && matches!(n.kind, NodeKind::Component { .. }));
    let second = find(s, |n| n.name == "Second" && matches!(n.kind, NodeKind::Component { .. }));
    let top = instance_of(s, button, None, 700);
    let card = instance_of(s, card_main, None, 800);
    // A nested swap override: the Card's Icon shows Second.
    let inner = s.doc().unwrap().node(card).unwrap().children[0];
    ex(s, "instance.swap", json!({"ids": [inner], "component": second}));
    // Property overrides: the bool hides the Dot, the instance swap property holds Second.
    let props = |s: &Session, k: &str| match &s.doc().unwrap().node(card_main).unwrap().kind {
        NodeKind::Component { props, .. } => props.iter().find(|(key, _)| key.starts_with(k)).map(|(key, _)| key.clone()).expect("a property"),
        _ => panic!("not a component"),
    };
    let (flag, swap) = (props(s, "showDot"), props(s, "icon"));
    ex(s, "instance.setProperties", json!({"ids": [card], "properties": {flag: false, swap: second.0}}));
    let plain = instance_of(s, second, None, 900);
    ([top, card, plain], card_main, second)
}

#[test]
fn swap_local_adopts_matched_assets_in_place_and_touches_no_instance() {
    let (_dir, mut s, lib, button) = local_library("adopt", adopt_build, |_| {});
    let ([top, card, plain], card_main, second) = adopt_instances(&mut s, button);
    let rect = idv(&ex(&mut s, "shape.rectangle", json!({"x": 0, "y": 300, "width": 10, "height": 10})));
    ex(&mut s, "style.apply", json!({"ids": [rect], "style": "Brand"}));
    let dot = idv(&ex(&mut s, "shape.rectangle", json!({"x": 50, "y": 300, "width": 10, "height": 10})));
    ex(&mut s, "variable.bind", json!({"ids": [dot], "field": "fill", "variable": "accent"}));
    let (style, var, coll) = {
        let doc = s.doc().unwrap();
        (
            doc.node(rect).unwrap().styles.fill.clone().unwrap(),
            doc.node(dot).unwrap().bound.values().next().cloned().unwrap(),
            doc.variables
                .collection_by_id(&doc.variables.get_by_id(doc.node(dot).unwrap().bound.values().next().unwrap()).unwrap().collection)
                .unwrap()
                .id
                .clone(),
        )
    };
    let before = s.doc().unwrap().libraries.clone();
    let parent = s.doc().unwrap().node(button).unwrap().parent;
    let nodes = s.doc().unwrap().node_count();
    assert!(s.doc().unwrap().library_store().is_none());
    let instances = [top, card, plain, rect, dot];
    let snap = snapshot(&s, &instances);
    let nested = snapshot(&s, &[card]);
    assert!(nested.len() > 1, "the Card instance has layers of its own");

    let rebuilt = crate::components::REBUILT.with(std::cell::Cell::get);
    let r = ex(&mut s, "library.swapLocal", json!({"to": lib}));
    assert_eq!(crate::components::REBUILT.with(std::cell::Cell::get), rebuilt, "moving the mains rebuilt no instance");
    assert_eq!((r["components"].as_u64(), r["styles"].as_u64(), r["variables"].as_u64()), (Some(3), Some(1), Some(1)), "{r}");
    assert_eq!((&r["unmatched"], &r["removed"]), (&json!([]), &json!([])), "{r}");
    assert_eq!(snapshot(&s, &instances), snap, "no instance or linked layer was touched");
    let doc = s.doc().unwrap();
    for main in [button, card_main, second] {
        assert!(doc.is_remote(main), "{main:?} moved into the store");
        assert_eq!(library_of(doc, main), Some(lib.as_str()));
        let rec = doc.libraries.components.iter().find(|c| c.key == main).expect("a record");
        assert_eq!((rec.library.as_str(), rec.root), (lib.as_str(), main));
        assert!(rec.ids.iter().all(|(a, b)| a == b) && rec.ids.len() == doc.subtree(main).len(), "identity ids over the whole subtree");
    }
    // Styles, variables and collections keep their plain local ids, now records of the library.
    assert!(
        is_remote_style(doc, &style)
            && doc.libraries.style_import(&style).is_some_and(|i| (i.library.as_str(), i.key.as_str()) == (lib.as_str(), style.as_str()))
    );
    assert!(doc.libraries.variable_import(&var).is_some_and(|i| i.local == var && i.key == var && i.library == lib));
    assert!(doc.libraries.collection_import(&coll).is_some_and(|i| i.local == coll && i.key == coll && i.library == lib));
    assert!(doc.validate().is_empty(), "{:?}", doc.validate());

    // One undo step restores the libraries and the main's place.
    s.undo().unwrap();
    let doc = s.doc().unwrap();
    assert_eq!(doc.libraries, before);
    assert_eq!(doc.node(button).unwrap().parent, parent);
    assert!(!doc.is_remote(button));
    assert!(doc.library_store().is_none() && doc.node_count() == nodes, "the store the command made is gone");
    assert_eq!(snapshot(&s, &instances), snap);
}

/// The library changes an adopted main and publishes: the module file sees the update and the
/// instances (keeping their overrides) follow it.
#[test]
fn swap_local_adopted_assets_take_library_updates() {
    let (_dir, mut s, mut l, lib, button) = local_library_open("adopt-update", adopt_build, |_| {});
    let ([top, ..], ..) = adopt_instances(&mut s, button);
    let label = s.doc().unwrap().node(top).unwrap().children[0];
    ex(&mut s, "text.set", json!({"id": label, "characters": "Buy"}));
    ex(&mut s, "library.swapLocal", json!({"to": lib}));
    assert_eq!(ex(&mut s, "library.updates", json!({}))["count"], 0, "nothing is stale right after adopting");
    let layers = s.doc().unwrap().subtree(top).len();

    ex(&mut l, "shape.ellipse", json!({"x": 80, "y": 10, "width": 8, "height": 8, "parent": button, "props": {"name": "Dot"}}));
    ex(&mut l, "library.publish", json!({}));
    ex(&mut l, "file.save", json!({}));
    let u = ex(&mut s, "library.updates", json!({}));
    assert!(u["count"].as_u64().unwrap() >= 1 && u.to_string().contains("Button"), "{u}");
    ex(&mut s, "library.acceptUpdates", json!({}));
    let doc = s.doc().unwrap();
    assert_eq!(doc.subtree(top).len(), layers + 1, "the instance gained the new layer");
    assert_eq!(doc.node(label).and_then(|n| n.kind.text()).map(|t| t.characters.clone()).as_deref(), Some("Buy"), "its override is kept");
    assert!(doc.is_remote(button) && main_of(&s, top) == button);
    assert_eq!(ex(&mut s, "library.updates", json!({}))["count"], 0);
    assert!(s.doc().unwrap().validate().is_empty(), "{:?}", s.doc().unwrap().validate());
}

/// A matched main that links a local style the library has no match for stays local, with the
/// reason; its instances are untouched.
#[test]
fn swap_local_keeps_a_main_that_uses_a_local_asset_local() {
    let build = |s: &mut Session| {
        let r = idv(&ex(s, "shape.rectangle", json!({"x": 0, "y": 600, "width": 10, "height": 10})));
        ex(s, "node.set", json!({"id": r, "props": {"fill": "#123456"}}));
        ex(s, "style.create", json!({"type": "paint", "name": "Mine", "from": r}));
        let tinted = idv(&ex(s, "frame.create", json!({"x": 0, "y": 650, "width": 30, "height": 30, "name": "Tinted"})));
        ex(s, "style.apply", json!({"ids": [tinted], "style": "Mine"}));
        ex(s, "component.create", json!({"ids": [tinted]}));
    };
    // The library has no "Mine" style.
    let trim = |l: &mut Session| {
        ex(l, "style.delete", json!({"style": "Mine"}));
    };
    let (_dir, mut s, lib, button) = local_library("adopt-blocked", build, trim);
    let tinted = find(&s, |n| n.name == "Tinted" && matches!(n.kind, NodeKind::Component { .. }));
    let (ti, bi) = (instance_of(&mut s, tinted, None, 900), instance_of(&mut s, button, None, 1000));
    let snap = snapshot(&s, &[ti, bi]);

    let r = ex(&mut s, "library.swapLocal", json!({"to": lib}));
    assert_eq!(r["components"].as_u64(), Some(1), "only the Button moved: {r}");
    let unmatched: Vec<&str> = r["unmatched"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
    assert!(unmatched.contains(&"component Tinted (uses local style Mine)"), "{r}");
    assert!(unmatched.contains(&"style Mine"), "{r}");
    let doc = s.doc().unwrap();
    assert!(!doc.is_remote(tinted) && doc.is_remote(button));
    assert_eq!(main_of(&s, ti), tinted);
    assert_eq!(snapshot(&s, &[ti, bi]), snap);
    assert!(doc.validate().is_empty(), "{:?}", doc.validate());
}

/// removeLocal only applies to match "name": adopting leaves nothing local to remove.
#[test]
fn swap_local_remove_local_removes_nothing_when_matching_by_id() {
    let (_dir, mut s, lib, button) = local_library("adopt-remove", |_| {}, |_| {});
    let inst = instance_of(&mut s, button, None, 200);
    let r = ex(&mut s, "library.swapLocal", json!({"to": lib, "removeLocal": true}));
    assert_eq!(r["removed"], json!([]), "{r}");
    assert_eq!((r["components"].as_u64(), r["styles"].as_u64(), r["variables"].as_u64()), (Some(1), Some(1), Some(1)), "{r}");
    let doc = s.doc().unwrap();
    assert!(doc.contains(button) && doc.is_remote(button) && main_of(&s, inst) == button);
    assert!(doc.styles.iter().any(|st| st.name == "Brand") && doc.variables.variables.iter().any(|v| v.name == "accent"));
}

/// A "Wired" main in both files; in the module file only, `wire` then makes an action out of
/// something the library lacks, which the main gets as an interaction. Returns the result, the
/// session and the main.
fn adopt_wired(tag: &str, wire: impl FnOnce(&mut Session) -> figcraft_doc::proto::Action) -> (Value, Session, NodeId) {
    let (_dir, mut s, lib, _button) = local_library(
        tag,
        |s| {
            frame_main(s, "Wired", 400);
        },
        |_| {},
    );
    let wired = find(&s, |n| n.name == "Wired" && matches!(n.kind, NodeKind::Component { .. }));
    let action = wire(&mut s);
    let it = figcraft_doc::proto::Interaction {
        trigger: Default::default(),
        actions: vec![action],
        transition: Default::default(),
        duration_ms: 300,
        easing: Default::default(),
        delay_ms: 0,
    };
    s.doc_mut().unwrap().get_mut(wired).unwrap().interactions.push(it);
    let r = ex(&mut s, "library.swapLocal", json!({"to": lib}));
    (r, s, wired)
}

/// Import strips variable actions and actions leading outside the copy, so a main with one that
/// names something local stays local: variables, variable modes and destinations.
#[test]
fn swap_local_keeps_a_main_with_an_interaction_on_local_assets_local() {
    use figcraft_doc::proto::Action;
    let local_var = |s: &mut Session| {
        ex(s, "variable.createCollection", json!({"name": "Local", "modes": ["A", "B"]}));
        ex(s, "variable.create", json!({"collection": "Local", "name": "flag", "type": "boolean", "value": true}));
    };
    let cases: [(&str, Box<dyn FnOnce(&mut Session) -> Action>, &str); 3] = [
        (
            "adopt-act-var",
            Box::new(move |s| {
                local_var(s);
                let id = s.doc().unwrap().variables.variables.iter().find(|v| v.name == "flag").unwrap().id.clone();
                Action::SetVariable { variable: id, value: json!(false), expr: None }
            }),
            "component Wired (uses local variable Local/flag)",
        ),
        (
            "adopt-act-mode",
            Box::new(move |s| {
                local_var(s);
                let c = s.doc().unwrap().variables.collections.iter().find(|c| c.name == "Local").unwrap().clone();
                Action::SetVariableMode { collection: c.id, mode: c.modes[0].id.clone() }
            }),
            "component Wired (uses local collection Local)",
        ),
        (
            "adopt-act-dest",
            Box::new(|s| {
                let f = idv(&ex(s, "frame.create", json!({"x": 0, "y": 900, "width": 50, "height": 50, "name": "Elsewhere"})));
                Action::Navigate { dest: f, preserve_scroll: false }
            }),
            "component Wired (uses local frame Elsewhere in an interaction)",
        ),
    ];
    for (tag, wire, reason) in cases {
        let (r, s, wired) = adopt_wired(tag, wire);
        let unmatched: Vec<&str> = r["unmatched"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
        assert!(unmatched.contains(&reason), "{tag}: {r}");
        assert_eq!(r["components"].as_u64(), Some(1), "{tag}: only the Button moved: {r}");
        assert!(!s.doc().unwrap().is_remote(wired), "{tag}");
    }
}

/// Ids are per-file counters: a library whose assets only share ids with the file's, not names,
/// is not the file's origin, and nothing is adopted.
#[test]
fn swap_local_adopts_only_assets_of_the_same_name() {
    let trim = |l: &mut Session| {
        let button = find(l, |n| n.name == "Button" && matches!(n.kind, NodeKind::Component { .. }));
        ex(l, "node.set", json!({"id": button, "props": {"name": "Other"}}));
        ex(l, "style.update", json!({"style": "Brand", "name": "Other"}));
        ex(l, "variable.update", json!({"variable": "accent", "name": "hue"}));
        ex(l, "variable.renameCollection", json!({"collection": "Theme", "name": "Palette"}));
    };
    let (_dir, mut s, lib, button) = local_library("adopt-names", |_| {}, trim);
    let before = s.doc().unwrap().libraries.clone();
    let r = ex(&mut s, "library.swapLocal", json!({"to": lib}));
    assert_eq!((r["components"].as_u64(), r["styles"].as_u64(), r["variables"].as_u64()), (Some(0), Some(0), Some(0)), "{r}");
    let mut unmatched: Vec<String> = r["unmatched"].as_array().unwrap().iter().filter_map(|v| v.as_str().map(String::from)).collect();
    unmatched.sort();
    assert_eq!(unmatched, ["collection Theme", "component Button", "style Brand", "variable Theme/accent"], "{r}");
    let doc = s.doc().unwrap();
    assert_eq!(doc.libraries, before);
    assert!(!doc.is_remote(button) && doc.library_store().is_none());
}

/// An adopted asset that differs from the library's is recorded at version 0, so the library lists
/// it as an update and accepting it brings the file's copy in line.
#[test]
fn swap_local_adopted_assets_that_differ_take_the_librarys_version() {
    let (_dir, mut s, lib, button) = local_library("adopt-differ", |_| {}, |_| {});
    // Used, so the update keeps it: a library copy nothing shows is pruned.
    instance_of(&mut s, button, None, 300);
    ex(&mut s, "node.set", json!({"id": button, "props": {"fill": "#ff0000"}}));
    ex(&mut s, "style.update", json!({"style": "Brand", "value": "#ff0000"}));
    ex(&mut s, "variable.set", json!({"variable": "accent", "mode": "Dark", "value": "#ff0000"}));
    let fill = |s: &Session, id: NodeId| s.doc().unwrap().node(id).unwrap().fills[0].solid_color().unwrap().to_hex();
    assert_eq!(fill(&s, button), "FF0000");

    let r = ex(&mut s, "library.swapLocal", json!({"to": lib}));
    assert_eq!((r["components"].as_u64(), r["styles"].as_u64(), r["variables"].as_u64()), (Some(1), Some(1), Some(1)), "{r}");
    let libs = s.doc().unwrap().libraries.clone();
    assert_eq!(libs.components.iter().map(|c| c.version).collect::<Vec<_>>(), [0]);
    assert_eq!(libs.styles.iter().map(|c| c.version).collect::<Vec<_>>(), [0]);
    assert_eq!(libs.variables.iter().map(|c| c.version).collect::<Vec<_>>(), [0]);
    let u = ex(&mut s, "library.updates", json!({}));
    assert!(u["count"].as_u64().unwrap() >= 3 && u.to_string().contains("Button"), "{u}");
    ex(&mut s, "library.acceptUpdates", json!({}));
    assert_eq!(fill(&s, button), "FFFFFF", "the library's Button");
    let doc = s.doc().unwrap();
    assert!(matches!(&doc.style("S:1").unwrap().kind, StyleKind::Paint { paints } if paints[0].solid_color().unwrap().to_hex() == "0000FF"));
    assert_eq!(ex(&mut s, "library.updates", json!({}))["count"], 0);
    assert!(s.doc().unwrap().validate().is_empty(), "{:?}", s.doc().unwrap().validate());
}

/// Adopting only moves a main: its layers keep what they stored (a text's width layout wouldn't
/// give) and no instance is rebuilt.
#[test]
fn swap_local_adopting_a_main_keeps_its_stored_layers() {
    let (_dir, mut s, lib, button) = local_library("adopt-stored", |_| {}, |_| {});
    let inst = instance_of(&mut s, button, None, 200);
    let label = s.doc().unwrap().node(button).unwrap().children[0];
    let doc = s.doc_mut().unwrap();
    doc.get_mut(label).unwrap().width = 33.0;
    // Stored as the file had it: nothing is pending to be laid out.
    doc.take_dirty();
    let copy = s.doc().unwrap().node(inst).unwrap().children[0];
    let snap = snapshot(&s, &[inst, label]);
    let rebuilt = crate::components::REBUILT.with(std::cell::Cell::get);
    ex(&mut s, "library.swapLocal", json!({"to": lib}));
    assert!(s.doc().unwrap().is_remote(button));
    assert_eq!(s.doc().unwrap().node(label).unwrap().width, 33.0, "the main's stored width");
    assert_eq!(crate::components::REBUILT.with(std::cell::Cell::get), rebuilt, "no instance rebuilt");
    assert_eq!(snapshot(&s, &[inst, label]), snap);
    assert_eq!(s.doc().unwrap().node(copy).map(|n| n.id), Some(copy));
}

/// What import copies along with a component (even an unpublished style, named with a leading
/// `_`) is adopted along with it; an unpublished style nothing adopted uses stays local.
#[test]
fn swap_local_adopts_the_unpublished_assets_an_adopted_main_uses() {
    let build = |s: &mut Session| {
        for (name, y) in [("_Extra", 600), ("_Spare", 650)] {
            let r = idv(&ex(s, "shape.rectangle", json!({"x": 0, "y": y, "width": 10, "height": 10})));
            ex(s, "node.set", json!({"id": r, "props": {"fill": "#123456"}}));
            ex(s, "style.create", json!({"type": "paint", "name": name, "from": r}));
        }
        let linked = idv(&ex(s, "frame.create", json!({"x": 0, "y": 700, "width": 30, "height": 30, "name": "Linked"})));
        ex(s, "style.apply", json!({"ids": [linked], "style": "_Extra"}));
        ex(s, "component.create", json!({"ids": [linked]}));
    };
    let (_dir, mut s, lib, _button) = local_library("adopt-unpublished", build, |_| {});
    let linked = find(&s, |n| n.name == "Linked" && matches!(n.kind, NodeKind::Component { .. }));
    let r = ex(&mut s, "library.swapLocal", json!({"to": lib}));
    assert_eq!((r["components"].as_u64(), r["styles"].as_u64()), (Some(2), Some(2)), "{r}");
    assert_eq!(r["unmatched"].as_array().map(|a| a.iter().filter_map(Value::as_str).collect::<Vec<_>>()), Some(vec!["style _Spare"]), "{r}");
    let doc = s.doc().unwrap();
    assert!(doc.is_remote(linked));
    let by_name = |n: &str| doc.styles.iter().find(|st| st.name == n).map(|st| st.id.clone()).unwrap();
    assert!(is_remote_style(doc, &by_name("_Extra")) && !is_remote_style(doc, &by_name("_Spare")));
    assert!(doc.validate().is_empty(), "{:?}", doc.validate());
}
