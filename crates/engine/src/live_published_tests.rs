//! A file published as a library keeps that library when its session's copy comes in: the
//! session's replica carries no library, so a later publish to the server kept a new id and files
//! linked to the library file couldn't follow it there.

use std::sync::Arc;

use serde_json::json;

use crate::Session;

#[test]
fn the_session_copy_of_a_published_file_keeps_its_library() {
    let mut s = Session::new();
    s.execute("node.create", &json!({"type": "component", "width": 40, "height": 40, "name": "button"})).unwrap();
    let id = s.execute("library.publish", &json!({})).unwrap()["id"].as_str().unwrap().to_string();
    let uid = s.ds().unwrap().uid;
    let mut copy = s.doc().unwrap().clone();
    copy.published = None;

    s.apply_remote(uid, Arc::new(copy));

    let kept = s.doc().unwrap().published.as_ref().map(|l| l.manifest.id.clone());
    assert_eq!(kept.as_deref(), Some(id.as_str()));
}
