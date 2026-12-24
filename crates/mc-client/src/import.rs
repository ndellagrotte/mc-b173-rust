//! Importing a vanilla save (PLAN_v4 D5, §3.5): the files of a world folder
//! (out of a zip, [`crate::world_zip`]) are checked by the simulation's
//! import validation ([`mc_sim::save::import::validate`]: the first block or
//! item id Beta 1.7.3 does not define refuses the world, and nothing is
//! written), then written into `saves/<name>`, `<name>` being the folder's
//! name made unused the way `GuiCreateWorld.generateUnusedFolderName` does it
//! (append `-`, GuiCreateWorld.java:52-58).
//!
//! The refusal dialog is WP-3.6's; here a refusal is an [`ImportError`].

use mc_sim::save::import::{ImportRefusal, validate};
use mc_sim::save::{MemoryStorage, SaveConverterMcRegion, SaveFormat, SaveStore, Storage};

use crate::cached_storage::SAVES_DIR;
use crate::clock::WallClock;

/// Why an import failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ImportError {
    /// The zip could not be read; the text says why.
    Read(String),
    /// D5: the save holds an id Beta 1.7.3 does not define (or cannot be
    /// read).
    Refused(ImportRefusal),
    /// Writing into the saves directory failed.
    Write(String),
}

impl std::fmt::Display for ImportError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ImportError::Read(m) => f.write_str(m),
            ImportError::Refused(r) => write!(f, "the world cannot be imported: {r}"),
            ImportError::Write(m) => write!(f, "cannot write the imported world: {m}"),
        }
    }
}

impl std::error::Error for ImportError {}

/// The in-memory prefix the folder is staged under for the check.
const STAGING: &str = "import";

/// A refusal of the staged copy, naming the file by its path in the world
/// folder (`level.dat`, not `import/level.dat`).
fn name_real_path(r: ImportRefusal) -> ImportRefusal {
    match r {
        ImportRefusal::Unreadable { path, reason } => ImportRefusal::Unreadable {
            path: path
                .strip_prefix(STAGING)
                .and_then(|p| p.strip_prefix('/'))
                .unwrap_or(&path)
                .to_string(),
            reason,
        },
        other => other,
    }
}

/// Imports the world folder `name` with `files` in it (by path) into the
/// `saves/` of `storage` (module docs); returns its directory name there.
pub fn import_files(
    storage: Box<dyn Storage>,
    name: &str,
    files: Vec<(String, Vec<u8>)>,
) -> Result<String, ImportError> {
    // Validate a staged copy: nothing touches the saves directory unless
    // every id is defined.
    let prefix = format!("{STAGING}/");
    let mut staged = MemoryStorage {
        blobs: files
            .into_iter()
            .map(|(rel, bytes)| (format!("{prefix}{rel}"), bytes))
            .collect(),
    };
    validate(&mut staged, STAGING).map_err(|r| ImportError::Refused(name_real_path(r)))?;

    let store = SaveStore::shared(storage, Box::new(WallClock));
    let mut loader = SaveConverterMcRegion::new(store.clone(), SAVES_DIR);
    let mut name = name.to_string();
    // generateUnusedFolderName, also skipping folders that exist without a
    // level.dat (the import must not merge into them).
    while loader.get_world_info(&name).is_some()
        || !store
            .borrow_mut()
            .storage
            .list(&format!("{SAVES_DIR}/{name}"))
            .unwrap_or_default()
            .is_empty()
    {
        name.push('-');
    }
    // level.dat last: without it an interrupted import is not a world, with
    // it all chunks are there.
    let (level_dat, others): (Vec<_>, Vec<_>) = staged
        .blobs
        .into_iter()
        .map(|(path, bytes)| (path[prefix.len()..].to_string(), bytes))
        .partition(|(rel, _)| rel.starts_with("level.dat"));
    for (rel, bytes) in others.into_iter().chain(level_dat) {
        store
            .borrow_mut()
            .storage
            .write(&format!("{SAVES_DIR}/{name}/{rel}"), &bytes)
            .map_err(|e| ImportError::Write(e.to_string()))?;
    }
    Ok(name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cached_storage::CachedStorage;

    fn level_dat(level_name: &str) -> Vec<u8> {
        use mc_sim::save::Tag;
        let info = mc_sim::world::info::WorldInfo::new(5, level_name);
        let data = info.get_nbt_tag_compound(0);
        let mut root = std::collections::BTreeMap::new();
        root.insert("Data".to_string(), Tag::Compound(data));
        mc_sim::save::mc_nbt::write_gzip("", &Tag::Compound(root)).unwrap()
    }

    fn import(
        s: &CachedStorage,
        name: &str,
        path: &str,
        bytes: &[u8],
    ) -> Result<String, ImportError> {
        let files = vec![(path.to_string(), bytes.to_vec())];
        import_files(Box::new(s.clone()), name, files)
    }

    #[test]
    fn imports_and_renames_on_collision() {
        let mut s = CachedStorage::default();
        let bytes = level_dat("My World");
        assert_eq!(
            import(&s, "MyWorld", "level.dat", &bytes),
            Ok("MyWorld".into())
        );
        assert_eq!(s.read("saves/MyWorld/level.dat"), Ok(Some(bytes.clone())));
        assert_eq!(
            import(&s, "MyWorld", "level.dat", &bytes),
            Ok("MyWorld-".into())
        );
    }

    #[test]
    fn a_folder_without_level_dat_is_refused_and_nothing_is_copied() {
        let mut s = CachedStorage::default();
        let e = import(&s, "Bad", "junk.txt", b"x").unwrap_err();
        assert!(matches!(e, ImportError::Refused(_)), "{e}");
        assert_eq!(s.list(""), Ok(vec![]));
        // The file is named by its path in the world folder.
        let (_, lines) = crate::gui::menu::import_refused::refusal_text(&e);
        assert!(lines[0].starts_with("Cannot read level.dat:"), "{lines:?}");
    }

    #[test]
    fn an_unknown_item_id_is_refused_with_its_id_and_nothing_is_copied() {
        use mc_sim::save::{Tag, TagType};
        use std::collections::BTreeMap;
        let mut s = CachedStorage::default();
        let mut stack = BTreeMap::new();
        stack.insert("id".to_string(), Tag::Short(4000));
        stack.insert("Count".to_string(), Tag::Byte(1));
        stack.insert("Damage".to_string(), Tag::Short(0));
        stack.insert("Slot".to_string(), Tag::Byte(3));
        let mut player = BTreeMap::new();
        player.insert(
            "Inventory".to_string(),
            Tag::List {
                elem: TagType::Compound,
                items: vec![Tag::Compound(stack)],
            },
        );
        let info = mc_sim::world::info::WorldInfo::new(5, "Modded");
        let data_c = info.get_nbt_tag_compound_with_player(Some(Tag::Compound(player)), 0);
        let mut root = BTreeMap::new();
        root.insert("Data".to_string(), Tag::Compound(data_c));
        let bytes = mc_sim::save::mc_nbt::write_gzip("", &Tag::Compound(root)).unwrap();
        let e = import(&s, "Modded", "level.dat", &bytes).unwrap_err();
        let ImportError::Refused(r) = &e else {
            panic!("{e}");
        };
        assert!(
            matches!(r, ImportRefusal::UnknownItem { id: 4000, .. }),
            "{r:?}"
        );
        assert!(e.to_string().contains("4000"), "{e}");
        assert_eq!(s.list(""), Ok(vec![]));
    }

    /// The reference testWorld when present (never committed, D8).
    #[test]
    fn the_reference_test_world_when_present() {
        let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../.reference/mc_b1.7.3-world/testWorld");
        if !src.exists() {
            return;
        }
        let mut s = CachedStorage::default();
        let files = crate::export::tests::read_tree(&src);
        assert_eq!(
            import_files(Box::new(s.clone()), "testWorld", files),
            Ok("testWorld".into())
        );
        assert!(s.read("saves/testWorld/level.dat").unwrap().is_some());
    }
}
