//! The game's [`Storage`] (docs/WEB_PORT_PLAN.md W6): the files in
//! memory, and an ordered queue of the changes that still have to reach the
//! disk ([`crate::write_queue`]). The game reads and writes at once; the
//! owner of the disk (`platform::web_storage`) empties the queue when it can.
//! Nothing here is the browser's own, so it is tested on the host.
//!
//! - **What is in memory.** Every file of the disk is known by name, but a
//!   file has bytes only once it was given them ([`CachedStorage::fill`]) or
//!   was written. Reading a file without bytes is an error, never "no such
//!   file": the save code would start a new region file over the old one.
//! - **`rename`** is queued as a write of the new name and a delete of the
//!   old one, in this order, because the browser's file system cannot rename
//!   over a file. A crash in between leaves both.
//! - **Crashes.** The disk always holds the state after some number of
//!   queued operations of each *group*, a world folder or a top-level
//!   directory or file. `level.dat`'s backup dance (SaveHandler.java:111-131)
//!   is safe against that.
//! - **Errors.** A failed operation stays queued, and so do the later ones of
//!   its group. Other groups go on, so a world can be deleted to make room
//!   while another cannot be written ([`CachedStorage::next_op`]).

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;
use std::sync::Arc;

use mc_sim::save::{Storage, StorageError};

use crate::write_queue::{Op, WriteQueue};

/// The saves directory (`new File(mcDataDir, "saves")`, Minecraft.java:237).
pub const SAVES_DIR: &str = "saves";

/// The storage (module docs). Clones share the files and the queue.
#[derive(Clone, Default)]
pub struct CachedStorage(Rc<RefCell<Cache>>);

#[derive(Default)]
struct Cache {
    /// Every file by path; `None`: its bytes are only on the disk.
    files: BTreeMap<String, Option<Arc<Vec<u8>>>>,
    queue: WriteQueue<String>,
    /// Called when the queue gets an operation.
    on_queued: Option<Rc<dyn Fn()>>,
}

/// The directory of the world `name`.
pub fn world_dir(name: &str) -> String {
    format!("{SAVES_DIR}/{name}")
}

/// The group (module docs) of a path.
fn group(path: &str) -> &str {
    let mut ends = path.match_indices('/').map(|(i, _)| i);
    let end = match path.strip_prefix(SAVES_DIR) {
        Some(rest) if rest.starts_with('/') => ends.nth(1),
        _ => ends.next(),
    };
    &path[..end.unwrap_or(path.len())]
}

/// Whether `path` is `dir` or in it.
fn is_under(path: &str, dir: &str) -> bool {
    path.strip_prefix(dir)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

/// The files the world list reads (`SaveHandler.loadWorldInfo`): their bytes
/// stay in memory.
fn is_level_dat(path: &str) -> bool {
    path.ends_with("/level.dat") || path.ends_with("/level.dat_old")
}

impl Cache {
    fn any_under(&self, dir: &str) -> bool {
        self.files.keys().any(|p| is_under(p, dir))
    }

    fn push(&mut self, op: Op<String>) {
        self.queue.push(op);
    }
}

impl CachedStorage {
    /// Calls `f` whenever there is something new in the queue. `f` must not
    /// use the storage at once.
    pub fn on_queued(&self, f: impl Fn() + 'static) {
        self.0.borrow_mut().on_queued = Some(Rc::new(f));
    }

    /// Makes the file `path` of the disk known, without its bytes.
    pub fn add_known(&self, path: &str) {
        let mut c = self.0.borrow_mut();
        c.files.entry(path.to_string()).or_insert(None);
    }

    /// The files that a world list, the settings and the statistics need and
    /// whose bytes are not in memory: everything but the insides of worlds.
    pub fn missing_at_start(&self) -> Vec<String> {
        let c = self.0.borrow();
        let missing = c.files.iter().filter(|(_, b)| b.is_none());
        missing
            .map(|(p, _)| p)
            .filter(|p| is_level_dat(p) || !is_under(p, SAVES_DIR))
            .cloned()
            .collect()
    }

    /// The files in the directory `dir` whose bytes are not in memory.
    pub fn missing_under(&self, dir: &str) -> Vec<String> {
        let c = self.0.borrow();
        let missing = c.files.iter().filter(|(_, b)| b.is_none());
        missing
            .map(|(p, _)| p)
            .filter(|p| is_under(p, dir))
            .cloned()
            .collect()
    }

    /// Gives the file `path` the bytes read from the disk, unless it was
    /// written or deleted meanwhile.
    pub fn fill(&self, path: &str, bytes: Vec<u8>) {
        let mut c = self.0.borrow_mut();
        if let Some(b @ None) = c.files.get_mut(path) {
            *b = Some(Arc::new(bytes));
        }
    }

    /// Forgets the bytes of all worlds but `name`, except what the world list
    /// needs and what has not reached the disk.
    pub fn forget_other_worlds(&self, name: &str) {
        let mut c = self.0.borrow_mut();
        let Cache { files, queue, .. } = &mut *c;
        let queued: BTreeSet<&String> = queue
            .iter()
            .filter_map(|op| match op {
                Op::Write { path, .. } => Some(path),
                _ => None,
            })
            .collect();
        let keep = world_dir(name);
        for (path, bytes) in files.iter_mut() {
            if is_under(path, SAVES_DIR)
                && !is_under(path, &keep)
                && !is_level_dat(path)
                && !queued.contains(path)
            {
                *bytes = None;
            }
        }
    }

    /// Deletes the world folders without a `level.dat` of any kind: what an
    /// interrupted import or deletion leaves. No screen shows them, and a new
    /// world of that name would take up their chunks. Returns their names.
    pub fn delete_leftovers(&self) -> Vec<String> {
        let mut dirs: BTreeMap<String, bool> = BTreeMap::new();
        for path in self.0.borrow().files.keys() {
            let dir = group(path);
            if is_under(path, SAVES_DIR) && dir.len() < path.len() && dir != SAVES_DIR {
                let level = is_level_dat(path) || path.ends_with("/level.dat_new");
                *dirs.entry(dir.to_string()).or_default() |= level;
            }
        }
        let leftovers = dirs.into_iter().filter(|(_, level)| !level);
        leftovers
            .map(|(dir, _)| {
                self.delete_dir(&dir);
                dir[SAVES_DIR.len() + 1..].to_string()
            })
            .collect()
    }

    /// Deletes everything in the directory `dir`.
    pub fn delete_dir(&self, dir: &str) {
        let paths: Vec<String> = {
            let c = self.0.borrow();
            let all = c.files.keys().filter(|p| is_under(p, dir));
            all.cloned().collect()
        };
        let mut storage = self.clone();
        for p in paths {
            // The path is one the storage has, so it cannot be refused.
            let _ = storage.delete(&p);
        }
    }

    /// Whether anything has not reached the disk. A storage that is being
    /// changed right now counts.
    pub fn has_pending(&self) -> bool {
        self.0.try_borrow().map_or(true, |c| !c.queue.is_empty())
    }

    /// Whether `dir` has no file any more.
    pub fn is_dir_empty(&self, dir: &str) -> bool {
        !self.0.borrow().any_under(dir)
    }

    /// Starts the next operation whose group is not in `blocked`, and returns
    /// it with its group; `None` when there is none. End it with
    /// [`CachedStorage::finish`]. Writes into a world that has been deleted
    /// since are left out: they may be what the full disk refused.
    pub fn next_op(&self, blocked: &BTreeSet<String>) -> Option<(String, Op<String>)> {
        let mut c = self.0.borrow_mut();
        let mut i = 0;
        loop {
            let (dir, write) = match c.queue.iter().nth(i)? {
                Op::Write { path, .. } => (group(path).to_string(), true),
                Op::Delete { path } => (group(path).to_string(), false),
            };
            if write && !c.any_under(&dir) {
                c.queue.discard(i);
            } else if blocked.contains(&dir) {
                i += 1;
            } else {
                return Some((dir, c.queue.start(i)));
            }
        }
    }

    /// The operation started last is `done`, or failed and stays queued.
    pub fn finish(&self, done: bool) {
        let mut c = self.0.borrow_mut();
        if done {
            c.queue.finish();
        } else {
            c.queue.abandon();
        }
    }

    /// Changes the files and queues operations with `f`, then says so.
    fn change(
        &self,
        f: impl FnOnce(&mut Cache) -> Result<(), StorageError>,
    ) -> Result<(), StorageError> {
        let on_queued = {
            let mut c = self.0.borrow_mut();
            f(&mut c)?;
            c.on_queued.clone()
        };
        if let Some(f) = on_queued {
            f();
        }
        Ok(())
    }
}

fn check(path: &str) -> Result<(), StorageError> {
    if path.is_empty()
        || path.starts_with('/')
        || path.contains('\\')
        || path
            .split('/')
            .any(|c| c.is_empty() || c == ".." || c == ".")
    {
        Err(StorageError::InvalidPath(path.to_string()))
    } else {
        Ok(())
    }
}

fn not_read(path: &str) -> StorageError {
    StorageError::Backend(format!("{path} has not been read from the disk yet"))
}

impl Storage for CachedStorage {
    fn read(&mut self, path: &str) -> Result<Option<Vec<u8>>, StorageError> {
        check(path)?;
        match self.0.borrow().files.get(path) {
            None => Ok(None),
            Some(Some(bytes)) => Ok(Some(bytes.as_ref().clone())),
            Some(None) => Err(not_read(path)),
        }
    }

    fn write(&mut self, path: &str, bytes: &[u8]) -> Result<(), StorageError> {
        check(path)?;
        self.change(|c| {
            let bytes = Arc::new(bytes.to_vec());
            c.files.insert(path.to_string(), Some(bytes.clone()));
            c.push(Op::Write {
                path: path.to_string(),
                bytes,
            });
            Ok(())
        })
    }

    fn list(&mut self, dir: &str) -> Result<Vec<String>, StorageError> {
        let prefix = if dir.is_empty() {
            String::new()
        } else {
            check(dir)?;
            format!("{dir}/")
        };
        let c = self.0.borrow();
        let names: BTreeSet<&str> = c
            .files
            .range(prefix.clone()..)
            .map_while(|(p, _)| p.strip_prefix(&prefix))
            .map(|rest| rest.split('/').next().unwrap_or(rest))
            .collect();
        Ok(names.into_iter().map(str::to_string).collect())
    }

    fn rename(&mut self, from: &str, to: &str) -> Result<(), StorageError> {
        check(from)?;
        check(to)?;
        self.change(|c| {
            let bytes = match c.files.get(from) {
                None => return Err(StorageError::NotFound(from.to_string())),
                Some(None) => return Err(not_read(from)),
                Some(Some(bytes)) => bytes.clone(),
            };
            if from == to {
                return Ok(());
            }
            c.files.remove(from);
            c.files.insert(to.to_string(), Some(bytes.clone()));
            c.push(Op::Write {
                path: to.to_string(),
                bytes,
            });
            c.push(Op::Delete {
                path: from.to_string(),
            });
            Ok(())
        })
    }

    fn delete(&mut self, path: &str) -> Result<(), StorageError> {
        check(path)?;
        self.change(|c| {
            if c.files.remove(path).is_some() {
                c.push(Op::Delete {
                    path: path.to_string(),
                });
            }
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use mc_sim::save::{
        FixedClock, MemoryStorage, SaveConverterMcRegion, SaveFormat, SaveHandler, SaveOldDir,
        SaveStore,
    };
    use mc_sim::world::info::WorldInfo;

    use super::*;

    /// Carries out `op` on `disk`.
    fn apply(disk: &mut MemoryStorage, op: &Op<String>) {
        match op {
            Op::Write { path, bytes } => disk.write(path, bytes).unwrap(),
            Op::Delete { path } => disk.delete(path).unwrap(),
        }
    }

    /// Empties the queue into `disk`.
    fn drain(s: &CachedStorage, disk: &mut MemoryStorage) {
        while let Some((_, op)) = s.next_op(&BTreeSet::new()) {
            apply(disk, &op);
            s.finish(true);
        }
        assert!(!s.has_pending());
    }

    #[test]
    fn it_is_a_storage() {
        let mut s = CachedStorage::default();
        assert_eq!(s.read("w/level.dat"), Ok(None));
        s.write("w/level.dat", b"abc").unwrap();
        s.write("w/region/r.0.0.mcr", b"x").unwrap();
        s.write("w-/a", b"y").unwrap();
        assert_eq!(s.read("w/level.dat"), Ok(Some(b"abc".to_vec())));
        assert_eq!(s.read("w/region"), Ok(None));
        assert_eq!(s.list("w").unwrap(), ["level.dat", "region"]);
        assert_eq!(s.list("").unwrap(), ["w", "w-"]);
        assert_eq!(s.list("nope").unwrap(), Vec::<String>::new());
        s.rename("w/level.dat", "w/level.dat_old").unwrap();
        assert_eq!(s.read("w/level.dat"), Ok(None));
        assert_eq!(s.read("w/level.dat_old"), Ok(Some(b"abc".to_vec())));
        assert!(matches!(
            s.rename("w/nope", "w/x"),
            Err(StorageError::NotFound(_))
        ));
        s.delete("w/level.dat_old").unwrap();
        s.delete("w/level.dat_old").unwrap();
        assert_eq!(s.list("w").unwrap(), ["region"]);
        for bad in ["", "/abs", "a/../b", "a//b"] {
            assert!(matches!(s.read(bad), Err(StorageError::InvalidPath(_))));
        }
        let mut disk = MemoryStorage::default();
        drain(&s, &mut disk);
        assert_eq!(disk.list("").unwrap(), ["w-", "w"]);
        assert_eq!(disk.blobs.len(), 2);
    }

    /// A file of the disk is not taken for a missing one before it is read,
    /// and what is read late does not undo a write.
    #[test]
    fn unread_files() {
        let mut s = CachedStorage::default();
        for p in [
            "options.txt",
            "stats/a.dat",
            "saves/A/level.dat",
            "saves/A/region/r.0.0.mcr",
            "saves/A/DIM-1/region/r.0.0.mcr",
            "saves/AB/level.dat_old",
        ] {
            s.add_known(p);
        }
        assert_eq!(
            s.missing_at_start(),
            [
                "options.txt",
                "saves/A/level.dat",
                "saves/AB/level.dat_old",
                "stats/a.dat"
            ]
        );
        let region = "saves/A/region/r.0.0.mcr";
        assert!(matches!(s.read(region), Err(StorageError::Backend(_))));
        assert!(matches!(
            s.rename(region, "saves/A/x"),
            Err(StorageError::Backend(_))
        ));
        assert_eq!(s.list("saves/A/region").unwrap(), ["r.0.0.mcr"]);
        assert_eq!(s.missing_under("saves/A").len(), 3);
        s.fill(region, vec![1]);
        assert_eq!(s.read(region), Ok(Some(vec![1])));
        s.write("saves/A/level.dat", b"new").unwrap();
        s.fill("saves/A/level.dat", b"old".to_vec());
        assert_eq!(s.read("saves/A/level.dat"), Ok(Some(b"new".to_vec())));
        s.delete("options.txt").unwrap();
        s.fill("options.txt", b"old".to_vec());
        assert_eq!(s.read("options.txt"), Ok(None));
        // Opening another world forgets this one's chunks, not before they
        // are on the disk.
        s.write(region, &[2]).unwrap();
        s.forget_other_worlds("AB");
        assert_eq!(s.read(region), Ok(Some(vec![2])));
        drain(&s, &mut MemoryStorage::default());
        s.forget_other_worlds("A");
        assert_eq!(s.read(region), Ok(Some(vec![2])));
        s.forget_other_worlds("AB");
        assert!(s.read(region).is_err());
        assert_eq!(s.read("saves/A/level.dat"), Ok(Some(b"new".to_vec())));
    }

    #[test]
    fn groups() {
        for (path, want) in [
            ("options.txt", "options.txt"),
            ("stats/a.dat", "stats"),
            ("saves/A/level.dat", "saves/A"),
            ("saves/A/DIM-1/region/r.0.0.mcr", "saves/A"),
            ("saves/stray", "saves/stray"),
            ("savesx/A/b", "savesx"),
        ] {
            assert_eq!(group(path), want, "{path}");
        }
    }

    /// One world cannot be written: the others can, and deleting it drops
    /// what it still had to write.
    #[test]
    fn a_failure_holds_up_its_world_only() {
        let mut s = CachedStorage::default();
        let mut disk = MemoryStorage::default();
        s.write("saves/A/level.dat", b"1").unwrap();
        drain(&s, &mut disk);
        s.write("saves/A/region/r.0.0.mcr", b"2").unwrap();
        s.write("saves/A/level.dat", b"3").unwrap();
        s.write("saves/B/level.dat", b"4").unwrap();
        let (dir, _) = s.next_op(&BTreeSet::new()).unwrap();
        assert_eq!(dir, "saves/A");
        s.finish(false);
        let blocked = BTreeSet::from([dir]);
        let (dir, op) = s.next_op(&blocked).unwrap();
        assert_eq!(dir, "saves/B");
        apply(&mut disk, &op);
        s.finish(true);
        assert!(s.next_op(&blocked).is_none());
        assert!(s.has_pending());
        // The failed write waits, with the newest bytes.
        s.write("saves/A/region/r.0.0.mcr", b"5").unwrap();
        s.delete_dir("saves/A");
        let mut left = Vec::new();
        while let Some((_, op)) = s.next_op(&BTreeSet::new()) {
            left.push(op.clone());
            apply(&mut disk, &op);
            s.finish(true);
        }
        assert!(left.iter().all(|op| matches!(op, Op::Delete { .. })));
        assert_eq!(disk.list("saves").unwrap(), ["B"]);
    }

    #[test]
    fn leftovers_go() {
        let s = CachedStorage::default();
        for p in [
            "options.txt",
            "saves/Cut/region/r.0.0.mcr",
            "saves/Cut/session.lock",
            "saves/Good/level.dat",
            "saves/Old/level.dat_old",
            "saves/New/level.dat_new",
            "saves/Nether/DIM-1/region/r.0.0.mcr",
        ] {
            s.add_known(p);
        }
        assert_eq!(s.delete_leftovers(), ["Cut", "Nether"]);
        assert_eq!(s.clone().list("saves").unwrap(), ["Good", "New", "Old"]);
        assert_eq!(s.clone().list("").unwrap(), ["options.txt", "saves"]);
    }

    /// Whatever the tab was doing when it was killed, the world is still
    /// there and its `level.dat` is one that was saved.
    #[test]
    fn a_world_survives_a_crash_at_every_point() {
        let s = CachedStorage::default();
        let mut disk = MemoryStorage::default();
        let store = SaveStore::shared(Box::new(s.clone()), Box::new(FixedClock(7)));
        let mut h = SaveOldDir::new(store.clone(), "saves", "W").unwrap();
        let mut info = WorldInfo::new(42, "W");
        let mut checked = 0;
        let mut newest_on_disk = 0;
        for save in 1..=60i64 {
            info.world_time = save;
            h.save_world_info_and_player(&mut info, None).unwrap();
            store
                .borrow_mut()
                .storage
                .write("saves/W/region/r.0.0.mcr", &[save as u8])
                .unwrap();
            // The disk keeps up now and then only, and is sometimes in the
            // middle of an operation when the next save comes.
            let steps = [0, 3, 1, 14, 5, 0, 2][save as usize % 7];
            for _ in 0..steps {
                let Some((_, op)) = s.next_op(&BTreeSet::new()) else {
                    break;
                };
                apply(&mut disk, &op);
                s.finish(true);
                let read = SaveConverterMcRegion::new(
                    SaveStore::shared(Box::new(disk.clone()), Box::new(FixedClock(7))),
                    "saves",
                )
                .get_world_info("W");
                match read {
                    Some(i) => {
                        // Never further back than the save before the last
                        // one that was seen.
                        assert!(i.world_time + 1 >= newest_on_disk, "{}", i.world_time);
                        newest_on_disk = newest_on_disk.max(i.world_time);
                        checked += 1;
                    }
                    None => assert_eq!(newest_on_disk, 0, "the world is gone at save {save}"),
                }
            }
        }
        assert!(checked > 100, "{checked}");
        drain(&s, &mut disk);
        for name in ["level.dat", "level.dat_old", "region/r.0.0.mcr"] {
            let path = format!("saves/W/{name}");
            assert_eq!(
                disk.read(&path).unwrap(),
                s.clone().read(&path).unwrap(),
                "{name}"
            );
        }
        assert_eq!(disk.read("saves/W/level.dat_new").unwrap(), None);
    }
}
