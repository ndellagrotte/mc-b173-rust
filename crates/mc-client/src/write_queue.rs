//! The ordered queue of writes both storages put between the game and the
//! disk: the native one ([`crate::storage`], emptied by a thread) and the
//! browser's ([`crate::cached_storage`], emptied by an async task).
//!
//! Operations are carried out in call order. A write of a file that is
//! already queued, with nothing touching that file in between, replaces the
//! queued bytes: an autosave that stores 24 chunks writes each region file
//! once. The operation being carried out ([`WriteQueue::start`]) is never
//! changed; it leaves the queue when it is done ([`WriteQueue::finish`]) or
//! goes back to waiting ([`WriteQueue::abandon`]).

use std::collections::VecDeque;
use std::sync::Arc;

/// A change of a file named by a `P`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Op<P> {
    /// The file gets these bytes (shared with readers while queued).
    Write {
        /// The file.
        path: P,
        /// All of its bytes.
        bytes: Arc<Vec<u8>>,
    },
    /// The file `from` replaces the file `to`.
    Rename {
        /// Its name so far.
        from: P,
        /// Its new name.
        to: P,
    },
    /// The file goes.
    Delete {
        /// The file.
        path: P,
    },
}

impl<P: PartialEq> Op<P> {
    fn touches(&self, p: &P) -> bool {
        match self {
            Op::Write { path, .. } | Op::Delete { path } => path == p,
            Op::Rename { from, to } => from == p || to == p,
        }
    }
}

/// What [`WriteQueue::push`] did with an operation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pushed {
    /// It is the queue's last.
    Added,
    /// Its bytes replaced those of a queued write.
    Coalesced,
}

/// What the queued operations make of a file ([`WriteQueue::resolve`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Resolved {
    /// None of them touches it: the disk is current.
    Untouched,
    /// It ends up deleted or renamed away.
    Gone,
    /// It ends up with these bytes.
    Bytes(Arc<Vec<u8>>),
    /// It ends up as another file, which only the disk has and a queued
    /// rename has not moved yet.
    OnDiskElsewhere,
}

/// The queue (module docs).
#[derive(Clone, Debug)]
pub struct WriteQueue<P> {
    ops: VecDeque<Op<P>>,
    /// The index of the operation being carried out.
    in_flight: Option<usize>,
}

impl<P> Default for WriteQueue<P> {
    fn default() -> Self {
        WriteQueue {
            ops: VecDeque::new(),
            in_flight: None,
        }
    }
}

impl<P: Clone + PartialEq> WriteQueue<P> {
    /// Whether everything is done.
    pub fn is_empty(&self) -> bool {
        self.ops.is_empty()
    }

    /// The operations not done yet, the one being carried out included.
    pub fn len(&self) -> usize {
        self.ops.len()
    }

    /// The operations not done yet, in order.
    pub fn iter(&self) -> impl Iterator<Item = &Op<P>> {
        self.ops.iter()
    }

    /// Queues `op` (module docs).
    pub fn push(&mut self, op: Op<P>) -> Pushed {
        if let Op::Write { path, bytes } = &op {
            let last = (0..self.ops.len())
                .rev()
                .find(|&i| self.ops[i].touches(path));
            if let Some(i) = last
                && self.in_flight != Some(i)
                && let Op::Write { bytes: queued, .. } = &mut self.ops[i]
            {
                *queued = bytes.clone();
                return Pushed::Coalesced;
            }
        }
        self.ops.push_back(op);
        Pushed::Added
    }

    /// What the queue makes of the file `p`.
    pub fn resolve(&self, p: &P) -> Resolved {
        self.resolve_before(p, self.ops.len())
    }

    /// [`WriteQueue::resolve`] by the first `upto` operations.
    fn resolve_before(&self, p: &P, upto: usize) -> Resolved {
        for i in (0..upto).rev() {
            match &self.ops[i] {
                Op::Write { path, bytes } if path == p => return Resolved::Bytes(bytes.clone()),
                Op::Delete { path } if path == p => return Resolved::Gone,
                Op::Rename { from, .. } if from == p => return Resolved::Gone,
                Op::Rename { from, to } if to == p => {
                    return match self.resolve_before(from, i) {
                        Resolved::Untouched => Resolved::OnDiskElsewhere,
                        r => r,
                    };
                }
                _ => {}
            }
        }
        Resolved::Untouched
    }

    /// Starts the operation at index `i` and returns it. One at a time.
    pub fn start(&mut self, i: usize) -> Op<P> {
        debug_assert!(self.in_flight.is_none());
        self.in_flight = Some(i);
        self.ops[i].clone()
    }

    /// The started operation is done.
    pub fn finish(&mut self) {
        if let Some(i) = self.in_flight.take() {
            self.ops.remove(i);
        }
    }

    /// The started operation failed and waits again, in its old place.
    pub fn abandon(&mut self) {
        self.in_flight = None;
    }

    /// Takes the operation at index `i` out, undone. Not while one is
    /// started.
    pub fn discard(&mut self, i: usize) {
        debug_assert!(self.in_flight.is_none());
        self.ops.remove(i);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(p: &'static str, b: u8) -> Op<&'static str> {
        Op::Write {
            path: p,
            bytes: Arc::new(vec![b]),
        }
    }

    fn bytes(b: u8) -> Resolved {
        Resolved::Bytes(Arc::new(vec![b]))
    }

    #[test]
    fn writes_coalesce_unless_something_is_in_between() {
        let mut q = WriteQueue::default();
        assert_eq!(q.push(write("a", 1)), Pushed::Added);
        assert_eq!(q.push(write("b", 1)), Pushed::Added);
        // The first write keeps its place and gets the new bytes.
        assert_eq!(q.push(write("a", 2)), Pushed::Coalesced);
        assert_eq!(
            q.iter().cloned().collect::<Vec<_>>(),
            [write("a", 2), write("b", 1)]
        );
        // After a delete or a rename the write is a new one.
        q.push(Op::Delete { path: "a" });
        assert_eq!(q.push(write("a", 3)), Pushed::Added);
        q.push(Op::Rename { from: "b", to: "c" });
        assert_eq!(q.push(write("b", 4)), Pushed::Added);
        assert_eq!(q.push(write("c", 5)), Pushed::Added);
        assert_eq!(q.len(), 7);
    }

    #[test]
    fn the_started_operation_is_left_alone() {
        let mut q = WriteQueue::default();
        q.push(write("a", 1));
        assert_eq!(q.start(0), write("a", 1));
        assert_eq!(q.push(write("a", 2)), Pushed::Added);
        assert_eq!(q.push(write("a", 3)), Pushed::Coalesced);
        assert_eq!(q.resolve(&"a"), bytes(3));
        q.finish();
        assert_eq!(q.iter().cloned().collect::<Vec<_>>(), [write("a", 3)]);
        // A failed one can take new bytes.
        q.start(0);
        q.abandon();
        assert_eq!(q.push(write("a", 4)), Pushed::Coalesced);
        assert_eq!(q.start(0), write("a", 4));
        q.finish();
        assert!(q.is_empty());
        assert_eq!(q.resolve(&"a"), Resolved::Untouched);
    }

    #[test]
    fn resolve_follows_renames() {
        let mut q = WriteQueue::default();
        q.push(Op::Rename { from: "a", to: "b" });
        assert_eq!(q.resolve(&"a"), Resolved::Gone);
        assert_eq!(q.resolve(&"b"), Resolved::OnDiskElsewhere);
        q.push(write("a", 1));
        q.push(Op::Rename { from: "a", to: "b" });
        assert_eq!(q.resolve(&"b"), bytes(1));
        q.push(Op::Delete { path: "b" });
        assert_eq!(q.resolve(&"b"), Resolved::Gone);
        assert_eq!(q.resolve(&"c"), Resolved::Untouched);
    }
}
