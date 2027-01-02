//! Spaces: apps, folders and sites that open together, each in its place.
use crate::opening::{site, Item, OnDesk, Target};
use serde::{Deserialize, Serialize};

pub const MAX_SPACES: usize = 30;
pub const MAX_ITEMS: usize = 40;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SpacesCfg {
    pub on: bool,
}
impl SpacesCfg {
    /// Brings what somebody wrote into the file by hand back to what can be used.
    pub fn repair(&mut self) {}
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Space {
    pub id: u32,
    pub name: String,
    pub desk: OnDesk,
    pub move_open: bool,
    pub items: Vec<Item>,
}
impl Default for Space {
    fn default() -> Self {
        Self { id: 0, name: String::new(), desk: OnDesk::Here, move_open: true, items: Vec::new() }
    }
}
impl Space {
    pub fn next_item_id(&self) -> u32 {
        self.items.iter().map(|i| i.id).max().unwrap_or(0) + 1
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Spaces {
    /// Random salt kept inside the sealed file, used to hash window titles without storing them.
    pub salt: String,
    pub list: Vec<Space>,
    pub next: u32,
}
impl Spaces {
    pub fn add(&mut self, name: &str, items: Vec<Item>) -> u32 {
        if self.list.len() >= MAX_SPACES {
            return 0;
        }
        let id = self.next.max(self.list.iter().map(|s| s.id).max().unwrap_or(0)) + 1;
        self.next = id;
        let mut s = Space { id, name: name.trim().to_string(), desk: OnDesk::Here, move_open: true, items };
        s.items.truncate(MAX_ITEMS);
        self.list.push(s);
        id
    }
    pub fn rename(&mut self, id: u32, name: &str) -> bool {
        let name = name.trim();
        if name.is_empty() {
            return false;
        }
        let Some(s) = self.list.iter_mut().find(|s| s.id == id) else { return false };
        s.name = name.to_string();
        true
    }
    pub fn remove(&mut self, id: u32) {
        self.list.retain(|s| s.id != id);
    }
    pub fn get(&self, id: u32) -> Option<&Space> {
        self.list.iter().find(|s| s.id == id)
    }
    pub fn get_mut(&mut self, id: u32) -> Option<&mut Space> {
        self.list.iter_mut().find(|s| s.id == id)
    }
    /// Brings a hand-edited or older file back within safe bounds.
    pub fn repair(&mut self) {
        self.list.truncate(MAX_SPACES);
        let mut used = Vec::with_capacity(self.list.len());
        let mut max_id = self.next;
        for s in &mut self.list {
            s.name = s.name.trim().to_string();
            if s.id == 0 || used.contains(&s.id) {
                max_id += 1;
                s.id = max_id;
            } else {
                max_id = max_id.max(s.id);
            }
            used.push(s.id);
            s.items.truncate(MAX_ITEMS);
            let mut next_item = 1u32;
            for it in &mut s.items {
                if it.id == 0 {
                    it.id = next_item;
                }
                next_item = next_item.max(it.id + 1);
                if let Target::Sites { urls } = &mut it.target {
                    urls.retain_mut(|u| {
                        let Some(ok) = site(u) else { return false };
                        *u = ok;
                        true
                    });
                }
            }
            s.items.retain(|it| !matches!(&it.target, Target::Sites { urls } if urls.is_empty()));
        }
        self.next = max_id;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::opening::Item;

    #[test]
    fn nothing_is_on_by_itself() {
        assert!(!SpacesCfg::default().on);
    }

    #[test]
    fn add_rename_remove_and_repair() {
        let mut sp = Spaces::default();
        let id = sp.add(
            "  Work  ",
            vec![
                Item { id: 1, target: Target::Sites { urls: vec!["https://example.com".into(), "javascript:bad".into()] }, name: "Web".into(), spot: None, mark: String::new(), elevated: false },
                Item { id: 2, target: Target::Sites { urls: vec!["file:///C:/a".into()] }, name: "Bad".into(), spot: None, mark: String::new(), elevated: false },
            ],
        );
        assert_eq!(id, 1);
        assert_eq!(sp.get(1).unwrap().name, "Work");
        assert!(sp.rename(1, "Daily"));
        assert!(!sp.rename(1, "   "));
        sp.repair();
        assert_eq!(sp.get(1).unwrap().items.len(), 1);
        if let Target::Sites { urls } = &sp.get(1).unwrap().items[0].target {
            assert_eq!(urls, &["https://example.com"]);
        } else {
            panic!("expected sites");
        }
        sp.remove(1);
        assert!(sp.list.is_empty());
    }

    #[test]
    fn unknown_fields_in_json_do_not_break_loading() {
        let raw = r#"{"salt":"abc","next":2,"extra":true,"list":[{"id":1,"name":"Dev","desk":"new","move_open":false,"future":1,"items":[{"id":1,"name":"Note","target":{"what":"app","id":"notepad.exe"},"mark":"0123"}]}]}"#;
        let mut sp: Spaces = serde_json::from_str(raw).unwrap();
        sp.repair();
        assert_eq!(sp.list[0].desk, OnDesk::New);
        assert!(!sp.list[0].move_open);
        assert_eq!(sp.list[0].items.len(), 1);
    }
}
