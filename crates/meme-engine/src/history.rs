//! The editor: a document with snapshot undo.

use crate::MemeDoc;

/// Snapshots kept for undo.
pub const UNDO_LIMIT: usize = 100;

/// Edits in one group share one undo step: typing in one field from focus
/// to blur, one drag of the size slider, or a run of arrow-key nudges.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    Typing(u32),
    Slider(u32),
    Nudge(u32),
}

#[derive(Clone, Debug)]
pub struct Editor {
    doc: MemeDoc,
    past: Vec<MemeDoc>,
    future: Vec<MemeDoc>,
    group: Option<Group>,
    /// Bumped on every change, so views and autosave can tell versions apart.
    revision: u64,
}

impl Editor {
    pub fn new(doc: MemeDoc) -> Self {
        Self {
            doc,
            past: Vec::new(),
            future: Vec::new(),
            group: None,
            revision: 0,
        }
    }

    pub fn doc(&self) -> &MemeDoc {
        &self.doc
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Applies `f`. A snapshot is recorded unless the edit continues the
    /// current group. Returns whether the document changed.
    pub fn edit(&mut self, group: Option<Group>, f: impl FnOnce(&mut MemeDoc)) -> bool {
        let before = self.doc.clone();
        f(&mut self.doc);
        if self.doc == before {
            return false;
        }
        if group.is_none() || group != self.group {
            self.past.push(before);
            if self.past.len() > UNDO_LIMIT {
                self.past.remove(0);
            }
        }
        self.group = group;
        self.future.clear();
        self.revision += 1;
        true
    }

    /// Closes the current group (a field lost focus, the slider was released).
    pub fn end_group(&mut self) {
        self.group = None;
    }

    pub fn can_undo(&self) -> bool {
        !self.past.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.future.is_empty()
    }

    pub fn undo(&mut self) -> bool {
        let Some(prev) = self.past.pop() else {
            return false;
        };
        self.future.push(std::mem::replace(&mut self.doc, prev));
        self.group = None;
        self.revision += 1;
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(next) = self.future.pop() else {
            return false;
        };
        self.past.push(std::mem::replace(&mut self.doc, next));
        self.group = None;
        self.revision += 1;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Base;
    use crate::edit;

    #[test]
    fn typing_is_one_step() {
        let mut d = MemeDoc::new(Base::Template { id: "t".into() });
        edit::add_text(&mut d, "classic");
        let mut e = Editor::new(d);
        for text in ["H", "Hi", "Hi!"] {
            e.edit(Some(Group::Typing(0)), |d| edit::set_text(d, 0, text));
        }
        e.end_group();
        e.edit(Some(Group::Typing(0)), |d| edit::set_text(d, 0, "Hi!!"));
        assert_eq!(e.doc().text_layer(0).unwrap().text, "Hi!!");
        assert!(e.undo());
        assert_eq!(e.doc().text_layer(0).unwrap().text, "Hi!");
        assert!(e.undo());
        assert_eq!(e.doc().text_layer(0).unwrap().text, "");
        assert!(!e.undo());
        assert!(e.redo());
        assert_eq!(e.doc().text_layer(0).unwrap().text, "Hi!");
        // A no-op edit records nothing.
        assert!(!e.edit(None, |_| {}));
        assert!(e.can_redo());
    }

    #[test]
    fn limit() {
        let mut e = Editor::new(MemeDoc::new(Base::Template { id: "t".into() }));
        for i in 0..150 {
            e.edit(None, |d| d.lang = Some(i.to_string()));
        }
        let mut steps = 0;
        while e.undo() {
            steps += 1;
        }
        assert_eq!(steps, UNDO_LIMIT);
    }
}
