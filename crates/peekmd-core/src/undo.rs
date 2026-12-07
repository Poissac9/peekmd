//! Grouped undo/redo. Consecutive typing (or consecutive backspaces) within a second, at
//! adjacent positions and without line breaks, merges into one step.

use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Selection {
    pub anchor: usize,
    pub head: usize,
}

impl Selection {
    pub fn caret(at: usize) -> Self {
        Selection { anchor: at, head: at }
    }
    pub fn new(anchor: usize, head: usize) -> Self {
        Selection { anchor, head }
    }
    pub fn range(&self) -> std::ops::Range<usize> {
        self.anchor.min(self.head)..self.anchor.max(self.head)
    }
    pub fn is_empty(&self) -> bool {
        self.anchor == self.head
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditKind {
    /// Typing characters.
    Insert,
    /// Backspace / delete of single characters.
    Delete,
    /// Anything else (paste, replace, cut, indent...). Never merges.
    Other,
}

#[derive(Clone, Debug)]
pub struct EditRecord {
    pub start: usize,
    pub old: String,
    pub new: String,
}

#[derive(Clone, Debug)]
pub struct Transaction {
    pub edits: Vec<EditRecord>,
    pub kind: EditKind,
    pub sel_before: Selection,
    pub sel_after: Selection,
    pub time: Instant,
    pub sealed: bool,
}

#[derive(Default)]
pub struct UndoStack {
    undo: Vec<Transaction>,
    redo: Vec<Transaction>,
}

const GROUP_WINDOW: Duration = Duration::from_millis(1000);
const MAX_STEPS: usize = 10_000;

impl UndoStack {
    /// Stop the current group: the next edit starts a new undo step (cursor moved, focus lost...).
    pub fn seal(&mut self) {
        if let Some(t) = self.undo.last_mut() {
            t.sealed = true;
        }
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn push(&mut self, rec: EditRecord, kind: EditKind, sel_before: Selection, sel_after: Selection) {
        self.redo.clear();
        let now = Instant::now();
        let breaks = rec.new.contains(['\n', '\r']) || rec.old.contains(['\n', '\r']);
        if !breaks && kind != EditKind::Other {
            if let Some(last) = self.undo.last_mut() {
                if !last.sealed
                    && last.kind == kind
                    && now.duration_since(last.time) < GROUP_WINDOW
                    && last.edits.len() == 1
                {
                    let prev = &mut last.edits[0];
                    let merged = match kind {
                        // typing continues right where the previous insert ended
                        EditKind::Insert if rec.old.is_empty() && prev.start + prev.new.len() == rec.start => {
                            // a space after a word starts a new step (word-wise undo)
                            let word_break = rec.new.starts_with(' ') && !prev.new.ends_with(' ');
                            if word_break {
                                false
                            } else {
                                prev.new.push_str(&rec.new);
                                true
                            }
                        }
                        // backspace: deleting the char just before the previous deletion
                        EditKind::Delete if rec.new.is_empty() && rec.start + rec.old.len() == prev.start && prev.new.is_empty() => {
                            prev.old.insert_str(0, &rec.old);
                            prev.start = rec.start;
                            true
                        }
                        // forward delete at the same spot
                        EditKind::Delete if rec.new.is_empty() && rec.start == prev.start && prev.new.is_empty() => {
                            prev.old.push_str(&rec.old);
                            true
                        }
                        _ => false,
                    };
                    if merged {
                        last.time = now;
                        last.sel_after = sel_after;
                        return;
                    }
                }
            }
        }
        self.push_transaction(Transaction {
            edits: vec![rec],
            kind,
            sel_before,
            sel_after,
            time: now,
            sealed: breaks,
        });
    }

    pub fn push_transaction(&mut self, t: Transaction) {
        self.redo.clear();
        if let Some(last) = self.undo.last_mut() {
            last.sealed = true;
        }
        self.undo.push(t);
        if self.undo.len() > MAX_STEPS {
            self.undo.remove(0);
        }
    }

    pub(crate) fn pop_undo(&mut self) -> Option<Transaction> {
        self.undo.pop()
    }
    pub(crate) fn push_redo(&mut self, mut t: Transaction) {
        t.sealed = true;
        self.redo.push(t);
    }
    pub(crate) fn pop_redo(&mut self) -> Option<Transaction> {
        self.redo.pop()
    }
    pub(crate) fn push_undone_back(&mut self, mut t: Transaction) {
        t.sealed = true;
        self.undo.push(t);
    }
}
