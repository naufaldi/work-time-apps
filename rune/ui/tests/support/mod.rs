#![allow(
    dead_code,
    reason = "shared helpers are used by only some UI test binaries"
)]

use rune::{Cx, El, Env, Key, KeyEvent, Mods, Runtime};

pub fn runtime<S: 'static>(
    state: S,
    view: fn(&S, &mut Cx<S>) -> El,
    size: (f32, f32),
) -> Runtime<S> {
    let mut rt = Runtime::new(state, view, size, Env::new(false, 1.0));
    settle(&mut rt);
    rt
}

pub fn settle<S: 'static>(rt: &mut Runtime<S>) {
    rt.frame(1.0 / 60.0);
    rt.settle_all();
    rt.frame(1.0 / 60.0);
    rt.frame(1.0 / 60.0);
}

pub fn press<S: 'static>(rt: &mut Runtime<S>, key: Key) {
    rt.key(KeyEvent {
        key,
        mods: Mods::default(),
    });
    settle(rt);
}

pub fn shift_tab<S: 'static>(rt: &mut Runtime<S>) {
    rt.key(KeyEvent {
        key: Key::Tab,
        mods: Mods {
            shift: true,
            ..Mods::default()
        },
    });
    settle(rt);
}

pub fn space<S: 'static>(rt: &mut Runtime<S>) {
    press(rt, Key::Text(" ".into()));
}

pub fn type_text<S: 'static>(rt: &mut Runtime<S>, s: &str) {
    for ch in s.chars() {
        rt.key(KeyEvent {
            key: Key::Text(ch.to_string()),
            mods: Mods::default(),
        });
        rt.frame(1.0 / 60.0);
    }
    settle(rt);
}

pub fn click<S: 'static>(rt: &mut Runtime<S>, key: &str) {
    let (x, y) = rt
        .find(key)
        .unwrap_or_else(|| panic!("nothing keyed {key:?} on screen"));
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    settle(rt);
}

pub fn rect<S: 'static>(rt: &Runtime<S>, key: &str) -> [f32; 4] {
    rt.elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some(key))
        .unwrap_or_else(|| panic!("nothing keyed {key:?}"))
        .rect
}

pub fn exists<S: 'static>(rt: &Runtime<S>, key: &str) -> bool {
    rt.elements()
        .into_iter()
        .any(|e| e.key.as_deref() == Some(key) && !e.exiting)
}

pub struct Focused {
    pub key: Option<String>,
    pub name: Option<String>,
    pub role: &'static str,
    pub visible: bool,
}

pub fn focused<S: 'static>(rt: &Runtime<S>) -> Option<Focused> {
    rt.elements()
        .into_iter()
        .find(|e| e.focused)
        .map(|e| Focused {
            key: e.key,
            name: e.accessible_name.or(e.label),
            role: e.role,
            visible: e.focus_visible,
        })
}

/// The accessibility node with `name`, from the tree screen readers get.
pub fn a11y_node(rt: &Runtime<impl Sized + 'static>, name: &str) -> Option<rune::rune_json::Value> {
    fn walk(v: &rune::rune_json::Value, name: &str) -> Option<rune::rune_json::Value> {
        if v["name"] == name || v["label"] == name {
            return Some(v.clone());
        }
        v["children"].as_array()?.iter().find_map(|c| walk(c, name))
    }
    walk(&rt.accessibility_json(), name)
}

pub fn has_state(node: &rune::rune_json::Value, state: &str) -> bool {
    node["states"]
        .as_array()
        .is_some_and(|a| a.iter().any(|s| s == state))
}
