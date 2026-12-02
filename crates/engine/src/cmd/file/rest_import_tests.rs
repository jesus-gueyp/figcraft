use super::*;

/// A synthetic REST API file JSON: a component with a text layer, an instance of it whose text
/// is overridden, and an image fill.
fn kit() -> Value {
    let at = |x: f64, y: f64| json!([[1, 0, x], [0, 1, y]]);
    let label = |id: &str, text: &str| {
        json!({"id": id, "name": "Label", "type": "TEXT", "relativeTransform": at(8.0, 8.0), "size": {"x": 40, "y": 20}, "characters": text,
               "style": {"fontFamily": "Inter", "fontSize": 14}, "fills": [{"type": "SOLID", "color": {"r": 0, "g": 0, "b": 0, "a": 1}}]})
    };
    json!({"name": "Kit", "document": {"id": "0:0", "type": "DOCUMENT", "children": [
        {"id": "0:1", "name": "Main", "type": "CANVAS", "backgroundColor": {"r": 0.9, "g": 0.9, "b": 0.9, "a": 1}, "children": [
            {"id": "1:1", "name": "Button", "type": "COMPONENT", "relativeTransform": at(0.0, 0.0), "size": {"x": 100, "y": 40},
             "fills": [{"type": "SOLID", "color": {"r": 0.2, "g": 0.4, "b": 1, "a": 1}}], "children": [label("1:2", "OK")]},
            {"id": "2:1", "name": "Button", "type": "INSTANCE", "componentId": "1:1", "relativeTransform": at(0.0, 100.0), "size": {"x": 100, "y": 40},
             "fills": [{"type": "SOLID", "color": {"r": 0.2, "g": 0.4, "b": 1, "a": 1}}], "children": [label("I2:1;1:2", "Go")]},
            {"id": "3:1", "name": "Photo", "type": "RECTANGLE", "relativeTransform": at(200.0, 0.0), "size": {"x": 30, "y": 20},
             "fills": [{"type": "IMAGE", "imageRef": "photo1", "scaleMode": "FILL"}]}
        ]}
    ]}, "components": {"1:1": {"key": "k", "name": "Button", "description": ""}}, "styles": {}})
}

fn instance(doc: &Document) -> &Node {
    doc.nodes().find(|n| matches!(n.kind, NodeKind::Instance { .. })).unwrap()
}

/// What a .fig import with a cached library component leaves: the main in the hidden store, a
/// visible instance of it and a layer linked to the main's layer.
fn cached_import() -> Document {
    let mut doc = Document::new("Cached");
    let page = doc.first_page().unwrap();
    let store = doc.ensure_library_store();
    let main = doc
        .create(
            store,
            NodeKind::Component { description: String::new(), props: Default::default(), prop_order: Vec::new() },
            "Cached main",
            0.0,
            0.0,
            20.0,
            20.0,
        )
        .unwrap();
    let body = doc.create(main, NodeKind::Rectangle, "Body", 0.0, 0.0, 20.0, 20.0).unwrap();
    let inst = doc.create(page, NodeKind::Instance { component: main, props: Default::default() }, "Cached instance", 0.0, 0.0, 20.0, 20.0).unwrap();
    let mut copy = doc.node(body).unwrap().clone();
    copy.id = doc.alloc_id();
    copy.parent = None;
    copy.source = Some(body);
    let copy_id = copy.id;
    doc.insert(copy, inst, None).unwrap();
    assert!(doc.is_remote(main) && doc.node(copy_id).unwrap().source == Some(body));
    doc
}

/// Pasting layers that use a cached main into another document leaves the main behind, as it
/// does for other mains that are not published: no link points at a layer of the target.
#[test]
fn pasting_instances_of_cached_components_leaves_no_dangling_links() {
    let src = cached_import();
    let mut doc = Document::new("Target");
    let page = doc.first_page().unwrap();
    for i in 0..8 {
        doc.create(page, NodeKind::Rectangle, &format!("Filler {i}"), 0.0, 0.0, 5.0, 5.0).unwrap();
    }
    let inst = src.nodes().find(|n| n.name == "Cached instance").unwrap().id;
    let ids = src.subtree(inst);
    let map: std::collections::BTreeMap<NodeId, NodeId> = ids.iter().map(|i| (*i, doc.alloc_id())).collect();
    let nodes: Vec<Node> = ids.iter().filter_map(|i| src.node(*i).cloned()).collect();
    doc.paste_nodes(&nodes, &map, inst, page, None).unwrap();
    crate::library::adopt_pasted(&mut doc, &src, None, &map).unwrap();
    let pasted = doc.node(map[&inst]).unwrap();
    let NodeKind::Instance { component, .. } = pasted.kind else { panic!() };
    assert!(!doc.contains(component), "the main stays behind: {component:?}");
    assert!(doc.node(pasted.children[0]).unwrap().source.is_none_or(|s| !doc.contains(s)));
}

#[test]
fn appending_pages_with_cached_library_components_brings_the_components() {
    let other = cached_import();
    let mut doc = Document::new("Target");
    let page = doc.first_page().unwrap();
    // Ids of the target that would collide with the other document's store.
    for i in 0..8 {
        doc.create(page, NodeKind::Rectangle, &format!("Filler {i}"), 0.0, 0.0, 5.0, 5.0).unwrap();
    }
    append_pages(&mut doc, &other).unwrap();
    assert!(doc.validate().is_empty(), "{:?}", doc.validate());
    assert!(crate::components::mirror_issues(&doc).is_empty(), "{:?}", crate::components::mirror_issues(&doc));
    let inst = doc.nodes().find(|n| n.name == "Cached instance").unwrap();
    let NodeKind::Instance { component, .. } = inst.kind else { panic!() };
    assert_eq!(doc.node(component).unwrap().name, "Cached main");
    assert!(doc.is_remote(component), "the main comes along into the store");
    let layer = doc.node(inst.children[0]).unwrap();
    assert_eq!(layer.source, doc.node(component).unwrap().children.first().copied());
}

#[test]
fn rest_json_loads_with_linked_instances() {
    let bytes = serde_json::to_vec(&kit()).unwrap();
    let (doc, warnings) = load_bytes(&bytes, "kit.json").unwrap();
    assert_eq!(doc.name, "Kit");
    assert!(warnings.iter().any(|w| w.contains("placeholder")), "{warnings:?}");
    let inst = instance(&doc);
    let NodeKind::Instance { component, .. } = inst.kind else { panic!() };
    assert_eq!(inst.source, Some(component));
    let main_label = doc.node(component).unwrap().children[0];
    let label = doc.node(inst.children[0]).unwrap();
    assert_eq!(label.source, Some(main_label));
    assert!(label.overrides.contains("characters"), "{:?}", label.overrides);
    assert!(crate::components::mirror_issues(&doc).is_empty());
    assert!(thumbnail(&doc).is_some());
}

#[test]
fn open_takes_data_and_a_name_as_a_new_unsaved_document() {
    let mut saved = Session::new();
    saved.execute("shape.rectangle", &json!({"x": 0, "y": 0, "width": 10, "height": 10})).unwrap();
    let bytes = file_bytes(saved.ds().unwrap()).unwrap();
    let data = base64::engine::general_purpose::STANDARD.encode(&bytes);
    let mut s = Session::new();
    let recent = s.prefs.recent_files.clone();
    let r = s.execute("file.open", &json!({"data": data, "name": "Dropped.figcraft"})).unwrap();
    let open = s.docs.len();
    assert_eq!(r["index"], open - 1, "a document of its own, made active");
    assert_eq!(s.ds().unwrap().path, None, "no path to save over");
    assert!(s.doc().unwrap().nodes().any(|n| matches!(n.kind, NodeKind::Rectangle)));
    assert_eq!(s.prefs.recent_files, recent, "nothing on disk to remember");
    assert!(s.execute("file.open", &json!({"data": data})).is_err(), "the name tells the format");
    assert!(s.execute("file.open", &json!({"data": "not base64!", "name": "x.svg"})).is_err());
    assert_eq!(s.docs.len(), open, "a refused open adds nothing");
}

#[test]
fn save_as_data_hands_back_the_file_and_marks_it_saved_once_delivered() {
    // The browser has no paths: Save as returns the file for a download (#969).
    let mut s = Session::new();
    s.execute("shape.rectangle", &json!({"x": 0, "y": 0, "width": 10, "height": 10})).unwrap();
    assert!(s.execute("file.saveAs", &json!({})).is_err(), "no path and no data: still asks for a path");
    let recent = s.prefs.recent_files.clone();
    let r = s.execute("file.saveAs", &json!({"data": true})).unwrap();
    assert_eq!(r["name"], "Untitled.figcraft");
    assert!(s.ds().unwrap().is_dirty(), "not delivered yet: a refused download must not lose the edits");
    s.execute("file.markSaved", &json!({})).unwrap();
    assert!(!s.ds().unwrap().is_dirty());
    assert_eq!(s.ds().unwrap().path, None, "still no path to save over");
    assert_eq!(s.prefs.recent_files, recent, "nothing on disk to remember");
    let mut t = Session::new();
    t.execute("file.open", &json!({"data": r["data"], "name": r["name"]})).unwrap();
    assert!(t.doc().unwrap().nodes().any(|n| matches!(n.kind, NodeKind::Rectangle)), "the bytes reopen");
}

#[test]
fn open_and_import_rest_json() {
    let dir = std::env::temp_dir().join(format!("figcraft-rest-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("images")).unwrap();
    let png = {
        let mut d = Document::new("x");
        let p = d.first_page().unwrap();
        let id = d.create(p, NodeKind::Rectangle, "R", 0.0, 0.0, 3.0, 2.0).unwrap();
        export_bytes(&d, &[id], ExportFormat::Png, 1.0).unwrap()
    };
    std::fs::write(dir.join("images").join("photo1.png"), &png).unwrap();
    let path = dir.join("kit.json");
    std::fs::write(&path, serde_json::to_vec(&kit()).unwrap()).unwrap();
    let path = path.to_string_lossy().to_string();

    let mut s = Session::new();
    let r = s.execute("file.open", &json!({"path": path})).unwrap();
    assert!(r["warnings"].as_array().is_some_and(|w| w.iter().all(|w| !w.as_str().unwrap_or("").contains("placeholder"))), "{r}");
    assert!(r.get("repairs").is_none());
    assert_eq!(s.ds().unwrap().path, None, "an import is never saved over its JSON");
    let doc = s.doc().unwrap();
    let photo = doc.nodes().find(|n| n.name == "Photo").unwrap();
    let figcraft_color::PaintKind::Image(img) = &photo.fills[0].kind else { panic!() };
    assert_eq!(doc.images.get(&img.image).map(|i| (i.width, i.height)), Some((3, 2)), "read from images/ next to the file");

    // Import into another document: pages are appended and references follow the new ids.
    let mut s = Session::new();
    let data = base64::engine::general_purpose::STANDARD.encode(serde_json::to_vec(&kit()).unwrap());
    let r = s.execute("file.import", &json!({"data": data, "name": "kit.json"})).unwrap();
    assert_eq!(r["pages"].as_array().map(Vec::len), Some(1));
    assert!(r["warnings"].is_array(), "{r}");
    let doc = s.doc().unwrap();
    assert_eq!(doc.pages.len(), 2);
    let page = doc.node(doc.pages[1]).unwrap();
    assert!(matches!(page.kind, NodeKind::Page { background, .. } if (background.r - 0.9).abs() < 1e-6));
    let inst = instance(doc);
    let NodeKind::Instance { component, .. } = inst.kind else { panic!() };
    assert!(doc.node(component).is_some_and(|c| matches!(c.kind, NodeKind::Component { .. })));
    let label = doc.node(inst.children[0]).unwrap();
    assert!(label.source.is_some_and(|src| doc.is_ancestor(component, src)));
    assert!(crate::components::mirror_issues(doc).is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}

/// A main component saved in the Dark mode (its paints cache the Dark alphas) and an instance of it
/// in a frame on Light: glass is white at 7.5% in Dark and grey at 50% in Light, the shadow black
/// at 60% in Dark and navy at 12% in Light, the corner radius 4 in Dark and 12 in Light.
fn modes_kit() -> Value {
    const COLL: &str = "VariableCollectionId:1:1";
    const GLASS: &str = "VariableID:1:10";
    const SHADOW: &str = "VariableID:1:11";
    const RADIUS: &str = "VariableID:1:12";
    const GHOST: &str = "VariableID:1:13";
    let at = |x: f64, y: f64| json!([[1, 0, x], [0, 1, y]]);
    let rgba = |r: f64, g: f64, b: f64, a: f64| json!({"r": r, "g": g, "b": b, "a": a});
    let glass = |id: &str, name: &str, opacity: f64| {
        let corner = json!({"type": "VARIABLE_ALIAS", "id": RADIUS});
        json!({"id": id, "name": name, "type": "RECTANGLE", "relativeTransform": at(0.0, 0.0), "size": {"x": 20, "y": 20}, "cornerRadius": 4,
               "strokes": [{"type": "SOLID", "color": rgba(0.0, 0.0, 0.0, 1.0)}], "strokeWeight": 4,
               "boundVariables": {"topLeftRadius": corner, "topRightRadius": corner, "bottomLeftRadius": corner, "bottomRightRadius": corner,
                                  "strokeWeight": corner},
               "fills": [{"type": "SOLID", "color": rgba(1.0, 1.0, 1.0, 1.0), "opacity": opacity,
                          "boundVariables": {"color": {"type": "VARIABLE_ALIAS", "id": GLASS}}}],
               "effects": [{"type": "DROP_SHADOW", "color": rgba(0.0, 0.0, 0.0, 0.6), "offset": {"x": 0, "y": 4}, "radius": 8, "visible": true,
                            "boundVariables": {"color": {"type": "VARIABLE_ALIAS", "id": SHADOW}}}]})
    };
    // The cached Dark alpha alone, and 60% of its own on it.
    // Ghost is clear in Dark and opaque in Light: its cached opacity is 0.
    let ghost = |id: String| {
        json!({"id": id, "name": "Ghost", "type": "RECTANGLE", "relativeTransform": at(0.0, 0.0), "size": {"x": 20, "y": 20},
               "fills": [{"type": "SOLID", "color": rgba(0.0, 0.0, 0.0, 1.0), "opacity": 0, "boundVariables": {"color": {"type": "VARIABLE_ALIAS", "id": GHOST}}}]})
    };
    let layers = |prefix: &str| {
        json!([glass(&format!("{prefix}5:2"), "Cached", 0.075), glass(&format!("{prefix}5:3"), "Own", 0.045), ghost(format!("{prefix}5:4"))])
    };
    json!({"name": "Modes", "document": {"id": "0:0", "type": "DOCUMENT", "children": [
        {"id": "0:1", "name": "Page", "type": "CANVAS", "children": [
            {"id": "5:1", "name": "Card", "type": "COMPONENT", "relativeTransform": at(0.0, 0.0), "size": {"x": 40, "y": 40}, "children": layers("")},
            {"id": "6:1", "name": "Light", "type": "FRAME", "relativeTransform": at(100.0, 0.0), "size": {"x": 60, "y": 60},
             "explicitVariableModes": {COLL: "1:1"}, "children": [
                {"id": "6:2", "name": "Card", "type": "INSTANCE", "componentId": "5:1", "relativeTransform": at(0.0, 0.0), "size": {"x": 40, "y": 40},
                 "children": layers("I6:2;")}
            ]}
        ]}
    ]}, "components": {"5:1": {"key": "k", "name": "Card", "description": ""}}, "styles": {},
    "meta": {
        "variableCollections": {COLL: {"id": COLL, "name": "Theme", "key": "c", "defaultModeId": "1:0", "remote": false, "hiddenFromPublishing": false,
            "variableIds": [GLASS, SHADOW, RADIUS, GHOST], "modes": [{"modeId": "1:0", "name": "Dark"}, {"modeId": "1:1", "name": "Light"}]}},
        "variables": {
            GLASS: {"id": GLASS, "name": "glass", "variableCollectionId": COLL, "resolvedType": "COLOR",
                    "valuesByMode": {"1:0": rgba(1.0, 1.0, 1.0, 0.075), "1:1": rgba(0.9, 0.9, 0.9, 0.5)}},
            SHADOW: {"id": SHADOW, "name": "shadow", "variableCollectionId": COLL, "resolvedType": "COLOR",
                     "valuesByMode": {"1:0": rgba(0.0, 0.0, 0.0, 0.6), "1:1": rgba(0.1, 0.1, 0.2, 0.12)}},
            RADIUS: {"id": RADIUS, "name": "radius", "variableCollectionId": COLL, "resolvedType": "FLOAT", "valuesByMode": {"1:0": 4, "1:1": 12}},
            GHOST: {"id": GHOST, "name": "ghost", "variableCollectionId": COLL, "resolvedType": "COLOR",
                    "valuesByMode": {"1:0": rgba(0.0, 0.0, 0.0, 0.0), "1:1": rgba(1.0, 1.0, 1.0, 1.0)}}
        }
    }})
}

#[test]
fn an_instance_in_another_mode_shows_that_modes_paints_and_effects() {
    let bytes = serde_json::to_vec(&modes_kit()).unwrap();
    let (doc, _) = load_bytes(&bytes, "modes.json").unwrap();
    let alpha = |n: &Node| n.fills[0].solid_color().unwrap().a;
    let shadow = |n: &Node| match &n.effects[0].kind {
        figcraft_doc::EffectKind::DropShadow(s) => s.color,
        other => panic!("{other:?}"),
    };
    let near = |a: f32, b: f32| (a - b).abs() < 2e-3;
    let named = |name: &str, inside_instance: bool| {
        doc.nodes().find(|n| n.name == name && n.source.is_some() == inside_instance).unwrap_or_else(|| panic!("{name}"))
    };
    // The main shows Dark, as saved.
    assert!(near(alpha(named("Cached", false)), 0.075), "{}", alpha(named("Cached", false)));
    assert!(near(alpha(named("Own", false)), 0.045));
    assert!(near(shadow(named("Cached", false)).a, 0.6));
    // The instance shows Light: the variable's alpha, times the opacity of its own.
    let cached = named("Cached", true);
    assert!(near(alpha(cached), 0.5), "{}", alpha(cached));
    assert!(near(alpha(named("Own", true)), 0.3), "{}", alpha(named("Own", true)));
    let c = shadow(cached);
    assert!(near(c.a, 0.12) && near(c.b, 0.2), "{c:?}");
    assert_eq!(named("Cached", false).corners.radii, [4.0; 4]);
    assert_eq!(cached.corners.radii, [12.0; 4]);
    // A bound stroke weight follows the mode too.
    assert_eq!(named("Cached", false).stroke.weight, 4.0);
    assert_eq!(cached.stroke.weight, 12.0);
    assert!(near(alpha(named("Ghost", false)), 0.0));
    assert!(near(alpha(named("Ghost", true)), 1.0), "{}", alpha(named("Ghost", true)));
}

/// A main saved in the Dark mode with a price whose characters carry their own fills, bound to
/// variables (`$` in the ink, the digits in a translucent glass), and an instance of it in a frame
/// on Light: ink is near black in Dark and near white in Light, glass white at 7.5% in Dark and grey
/// at 50% in Light.
fn run_modes_kit() -> Value {
    const COLL: &str = "VariableCollectionId:1:1";
    const INK: &str = "VariableID:1:20";
    const GLASS: &str = "VariableID:1:21";
    let at = |x: f64, y: f64| json!([[1, 0, x], [0, 1, y]]);
    let rgba = |r: f64, g: f64, b: f64, a: f64| json!({"r": r, "g": g, "b": b, "a": a});
    let bound = |var: &str| json!({"color": {"type": "VARIABLE_ALIAS", "id": var}});
    let price = |id: String| {
        json!({"id": id, "name": "Price", "type": "TEXT", "relativeTransform": at(0.0, 0.0), "size": {"x": 60, "y": 20}, "characters": "$85.00",
               "style": {"fontFamily": "Inter", "fontSize": 14},
               "fills": [{"type": "SOLID", "color": rgba(0.04, 0.04, 0.04, 1.0), "boundVariables": bound(INK)}],
               "characterStyleOverrides": [1, 2, 2, 2, 2, 2],
               "styleOverrideTable": {
                   "1": {"fills": [{"type": "SOLID", "color": rgba(0.04, 0.04, 0.04, 1.0), "boundVariables": bound(INK)}]},
                   "2": {"fills": [{"type": "SOLID", "color": rgba(1.0, 1.0, 1.0, 1.0), "opacity": 0.075, "boundVariables": bound(GLASS)}]}
               }})
    };
    json!({"name": "Run modes", "document": {"id": "0:0", "type": "DOCUMENT", "children": [
        {"id": "0:1", "name": "Page", "type": "CANVAS", "children": [
            {"id": "5:1", "name": "Card", "type": "COMPONENT", "relativeTransform": at(0.0, 0.0), "size": {"x": 60, "y": 20},
             "children": [price("5:2".into())]},
            {"id": "6:1", "name": "Light", "type": "FRAME", "relativeTransform": at(100.0, 0.0), "size": {"x": 80, "y": 40},
             "explicitVariableModes": {COLL: "1:1"}, "children": [
                {"id": "6:2", "name": "Card", "type": "INSTANCE", "componentId": "5:1", "relativeTransform": at(0.0, 0.0), "size": {"x": 60, "y": 20},
                 "children": [price("I6:2;5:2".into())]}
            ]}
        ]}
    ]}, "components": {"5:1": {"key": "k", "name": "Card", "description": ""}}, "styles": {},
    "meta": {
        "variableCollections": {COLL: {"id": COLL, "name": "Theme", "key": "c", "defaultModeId": "1:0", "remote": false, "hiddenFromPublishing": false,
            "variableIds": [INK, GLASS], "modes": [{"modeId": "1:0", "name": "Dark"}, {"modeId": "1:1", "name": "Light"}]}},
        "variables": {
            INK: {"id": INK, "name": "ink", "variableCollectionId": COLL, "resolvedType": "COLOR",
                  "valuesByMode": {"1:0": rgba(0.04, 0.04, 0.04, 1.0), "1:1": rgba(0.98, 0.98, 0.98, 1.0)}},
            GLASS: {"id": GLASS, "name": "glass", "variableCollectionId": COLL, "resolvedType": "COLOR",
                    "valuesByMode": {"1:0": rgba(1.0, 1.0, 1.0, 0.075), "1:1": rgba(0.9, 0.9, 0.9, 0.5)}}
        }
    }})
}

/// Characters' own fills bound to variables show the mode of the layer they are on, as the
/// layer's fills do.
#[test]
fn characters_bound_to_variables_show_the_mode_of_their_layer() {
    let bytes = serde_json::to_vec(&run_modes_kit()).unwrap();
    let (doc, _) = load_bytes(&bytes, "run-modes.json").unwrap();
    let price = |inside_instance: bool| doc.nodes().find(|n| n.name == "Price" && n.source.is_some() == inside_instance).unwrap();
    // The colour each run draws: its paint's colour with the paint's opacity on it.
    let drawn = |n: &Node| -> Vec<(f32, f32)> {
        let NodeKind::Text(t) = &n.kind else { panic!("{:?}", n.kind) };
        t.runs
            .iter()
            .map(|r| {
                let p = &r.style.fills.as_ref().unwrap()[0];
                let c = p.solid_color().unwrap();
                (c.r, c.a)
            })
            .collect()
    };
    let near = |a: &[(f32, f32)], b: &[(f32, f32)]| a.len() == b.len() && a.iter().zip(b).all(|(x, y)| (x.0 - y.0).abs() < 2e-3 && (x.1 - y.1).abs() < 2e-3);
    // The main shows Dark, as saved.
    let main = drawn(price(false));
    assert!(near(&main, &[(0.04, 1.0), (1.0, 0.075)]), "{main:?}");
    // The instance shows Light, as its layer's fill does.
    let inst = drawn(price(true));
    assert!(near(&inst, &[(0.98, 1.0), (0.9, 0.5)]), "{inst:?}");
    assert!((price(true).fills[0].solid_color().unwrap().r - 0.98).abs() < 2e-3);
    // Back on the default mode, the instance's characters follow.
    let mut doc = doc;
    let frame = doc.nodes().find(|n| n.name == "Light").unwrap().id;
    doc.get_mut(frame).unwrap().var_modes.clear();
    crate::cmd::styles::apply_bindings(&mut doc);
    let inst = drawn(doc.nodes().find(|n| n.name == "Price" && n.source.is_some()).unwrap());
    assert!(near(&inst, &[(0.04, 1.0), (1.0, 0.075)]), "{inst:?}");
}

/// Recolouring characters bound to a variable sticks: the edited run drops its binding (the
/// variable would write its colour back), the others keep theirs.
#[test]
fn recolouring_bound_characters_drops_their_binding() {
    let bytes = serde_json::to_vec(&run_modes_kit()).unwrap();
    let (doc, _) = load_bytes(&bytes, "run-modes.json").unwrap();
    let main = doc.nodes().find(|n| n.name == "Price" && n.source.is_none()).unwrap().id;
    let runs = |n: &Node| n.bound.keys().filter(|k| k.starts_with("runs/")).cloned().collect::<Vec<_>>();
    assert_eq!(runs(doc.node(main).unwrap()), ["runs/0-1/fills/0/color", "runs/1-6/fills/0/color"]);
    let mut s = crate::Session::with_document(doc);
    s.execute("text.style", &json!({"ids": [main.0], "start": 0, "end": 1, "textFills": ["#FF0000"]})).unwrap();
    let doc = s.doc().unwrap();
    let n = doc.node(main).unwrap();
    assert_eq!(runs(n), ["runs/1-6/fills/0/color"]);
    let NodeKind::Text(t) = &n.kind else { panic!() };
    assert_eq!(t.runs[0].style.fills.as_ref().unwrap()[0].solid_color().unwrap().to_rgba8(), [255, 0, 0, 255]);
}

/// "AABBCC": AA red, BB bound to `ink` (near black in Dark, near white in Light), CC blue.
fn three_runs() -> (crate::Session, NodeId) {
    const COLL: &str = "VariableCollectionId:1:1";
    const INK: &str = "VariableID:1:20";
    let rgba = |r: f64, g: f64, b: f64, a: f64| json!({"r": r, "g": g, "b": b, "a": a});
    let kit = json!({"name": "Three", "document": {"id": "0:0", "type": "DOCUMENT", "children": [
        {"id": "0:1", "name": "Page", "type": "CANVAS", "children": [
            {"id": "5:2", "name": "T", "type": "TEXT", "relativeTransform": [[1, 0, 0], [0, 1, 0]], "size": {"x": 60, "y": 20}, "characters": "AABBCC",
             "style": {"fontFamily": "Inter", "fontSize": 14},
             "fills": [{"type": "SOLID", "color": rgba(0.0, 0.0, 0.0, 1.0)}],
             "characterStyleOverrides": [1, 1, 2, 2, 3, 3],
             "styleOverrideTable": {
                 "1": {"fills": [{"type": "SOLID", "color": rgba(1.0, 0.0, 0.0, 1.0)}]},
                 "2": {"fills": [{"type": "SOLID", "color": rgba(0.04, 0.04, 0.04, 1.0), "boundVariables": {"color": {"type": "VARIABLE_ALIAS", "id": INK}}}]},
                 "3": {"fills": [{"type": "SOLID", "color": rgba(0.0, 0.0, 1.0, 1.0)}]}
             }}
        ]}
    ]}, "components": {}, "styles": {},
    "meta": {
        "variableCollections": {COLL: {"id": COLL, "name": "Theme", "key": "c", "defaultModeId": "1:0", "remote": false, "hiddenFromPublishing": false,
            "variableIds": [INK], "modes": [{"modeId": "1:0", "name": "Dark"}, {"modeId": "1:1", "name": "Light"}]}},
        "variables": {
            INK: {"id": INK, "name": "ink", "variableCollectionId": COLL, "resolvedType": "COLOR",
                  "valuesByMode": {"1:0": rgba(0.04, 0.04, 0.04, 1.0), "1:1": rgba(0.98, 0.98, 0.98, 1.0)}}
        }
    }});
    let (doc, _) = load_bytes(&serde_json::to_vec(&kit).unwrap(), "three.json").unwrap();
    let id = doc.nodes().find(|n| n.name == "T").unwrap().id;
    (crate::Session::with_document(doc), id)
}

/// Each run's range and the colour of its own first paint.
fn run_colors(s: &crate::Session, id: NodeId) -> Vec<(usize, usize, [u8; 4])> {
    let NodeKind::Text(t) = &s.doc().unwrap().node(id).unwrap().kind else { panic!() };
    t.runs.iter().map(|r| (r.start, r.end, r.style.fills.as_ref().unwrap()[0].solid_color().unwrap().to_rgba8())).collect()
}

/// Deleting the characters before a bound run moves its binding along: the run that slides into
/// its old range keeps its colour, and the bound run still follows the mode.
#[test]
fn deleting_before_bound_characters_moves_their_binding_along() {
    let (mut s, id) = three_runs();
    s.execute("text.edit.begin", &json!({"id": id.0, "caret": 2})).unwrap();
    crate::canvas::textedit::key(&mut s, "Backspace", false, false, false).unwrap();
    crate::canvas::textedit::key(&mut s, "Backspace", false, false, false).unwrap();
    assert_eq!(run_colors(&s, id), [(0, 2, [10, 10, 10, 255]), (2, 4, [0, 0, 255, 255])]);
    s.execute("text.edit.end", &json!({})).unwrap();
    let page = s.page().unwrap();
    s.execute("variable.setMode", &json!({"ids": [page.0], "collection": "VariableCollectionId:1:1", "mode": "1:1"})).unwrap();
    assert_eq!(run_colors(&s, id), [(0, 2, [250, 250, 250, 255]), (2, 4, [0, 0, 255, 255])]);
}

/// Typing inside a bound run grows the run and its binding with it.
#[test]
fn typing_inside_bound_characters_keeps_their_binding() {
    let (mut s, id) = three_runs();
    s.execute("text.edit.begin", &json!({"id": id.0, "caret": 3})).unwrap();
    crate::canvas::textedit::insert(&mut s, "X").unwrap();
    s.execute("text.edit.end", &json!({})).unwrap();
    let page = s.page().unwrap();
    s.execute("variable.setMode", &json!({"ids": [page.0], "collection": "VariableCollectionId:1:1", "mode": "1:1"})).unwrap();
    assert_eq!(run_colors(&s, id), [(0, 2, [255, 0, 0, 255]), (2, 5, [250, 250, 250, 255]), (5, 7, [0, 0, 255, 255])]);
}
