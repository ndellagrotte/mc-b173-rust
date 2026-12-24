//! Checking a world before it is exported (PLAN_v4 D5, WP-4.5), and what an
//! export reports. [`crate::world_zip`] makes the zip, reads it back and
//! compares it with the world; `docs/EXPORT.md` tells the player's side.
//!
//! [`world_digest`] validates a copy of the world's files in memory:
//!
//! - `level.dat` and every block and item id
//!   ([`mc_sim::save::import::validate`], the import's scan): the first id
//!   Beta 1.7.3 does not define refuses the export
//!   ([`ExportError::Refused`]);
//! - `SaveOldDir.loadWorldInfo` reads it, with McRegion's save version;
//! - every chunk the region headers list is loaded by the simulation's
//!   `McRegionChunkLoader`; one that cannot be is named
//!   ([`ExportError::Corrupt`]).
//!
//! The digest holds blake3 hashes: the five arrays of each loaded `Chunk` (the
//! Tier S `chunk_digest` with `"stage":"loaded"`, tests/golden/README.md) and
//! its stored NBT tree, the `level.dat` tree, and every file's bytes.
//!
//! An open world is saved first (`World.saveWorld(true)`, by
//! [`export_from_game`]); from the world list the world is closed and its
//! files are complete. Vanilla runs `saveWorld(true)` only on quit or a
//! world change: a full save writes every modified chunk and resets its
//! `isModified` and `lastSaveTime`, so after an in-game export (the dev
//! action) the later autosaves of that run write other chunks than an
//! unexported run would (a dev-run divergence; the UI exports a closed
//! world). The screens are [`crate::gui::menu::export_world`]; the dev action
//! is `export_world` (crates/mc-client/README.md).

use std::path::PathBuf;

use mc_sim::save::chunk_loader::discard;
use mc_sim::save::import::{ImportRefusal, validate};
use mc_sim::save::save_handler::world_info_from_level_dat;
use mc_sim::save::{
    ChunkLoader, FixedClock, McRegionChunkLoader, MemoryStorage, RegionFile, SaveFormat,
    SaveHandler, SaveOldDir, SaveStore, SharedSaveStore, Storage, Tag, path_join,
};
use mc_sim::world::{World, WorldEnvironment};
use serde_json::{Value, json};

use crate::game::Game;
use crate::platform;

/// The storage directory a world is staged under for the checks.
const STAGE: &str = "world";

/// McRegion's save version (`SaveOldDir.saveWorldInfoAndPlayer` sets it,
/// SaveOldDir.java:22-25; `SaveConverterMcRegion.isOldMapFormat` compares
/// with it, SaveConverterMcRegion.java:57-60).
pub const MCREGION_VERSION: i32 = 19132;

/// Why an export failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ExportError {
    /// There is no world of that name.
    NoWorld(String),
    /// Saving the open world first failed.
    Save(String),
    /// The world folder could not be read.
    Read(String),
    /// D5: an id Beta 1.7.3 does not define, or data the scan cannot read.
    Refused(ImportRefusal),
    /// A part of the save the simulation's loaders cannot load.
    Corrupt {
        /// The file as staged (`world/…`); `rel` gives the path inside
        /// the world folder, which the messages show.
        path: String,
        /// Why.
        reason: String,
    },
    /// Writing the copy failed.
    Write(String),
    /// The copy, read back, differs from the source.
    Mismatch(String),
}

/// A storage path under [`STAGE`] → the path inside the world folder.
pub(crate) fn rel(path: &str) -> &str {
    path.strip_prefix(STAGE)
        .and_then(|p| p.strip_prefix('/'))
        .unwrap_or(path)
}

impl std::fmt::Display for ExportError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ExportError::NoWorld(m) => write!(f, "no such world: {m}"),
            ExportError::Save(m) => write!(f, "cannot save the world first: {m}"),
            ExportError::Read(m) => write!(f, "cannot read the world: {m}"),
            ExportError::Refused(r) => write!(f, "the world cannot be exported: {r}"),
            ExportError::Corrupt { path, reason } => {
                write!(f, "the world cannot be exported: {}: {reason}", rel(path))
            }
            ExportError::Write(m) => write!(f, "cannot write the copy: {m}"),
            ExportError::Mismatch(m) => write!(f, "the copy does not match the world: {m}"),
        }
    }
}

impl std::error::Error for ExportError {}

/// One chunk's digest (module docs): blake3 (hex) of the loaded
/// `Chunk`'s arrays and of its stored NBT tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChunkDigest {
    /// 0 for `region/`, -1 for `DIM-1/region/`.
    pub dimension: i32,
    /// Chunk x.
    pub x: i32,
    /// Chunk z.
    pub z: i32,
    /// `Chunk.blocks`.
    pub blocks: String,
    /// `data.data`.
    pub data: String,
    /// `skylightMap.data`.
    pub skylight: String,
    /// `blocklightMap.data`.
    pub blocklight: String,
    /// `heightMap`.
    pub heightmap: String,
    /// The stored compound (`{"": {Level: …}}`), re-encoded canonically
    /// (compounds in key order), so entities and tile entities count too.
    pub nbt: String,
}

/// A world's digest (module docs).
#[derive(Clone, Debug)]
pub struct WorldDigest {
    /// `LevelName`.
    pub level_name: String,
    /// `RandomSeed`.
    pub seed: i64,
    /// `Time`.
    pub time: i64,
    /// The player's `Pos`, if `level.dat` holds a player.
    pub player_pos: Option<[f64; 3]>,
    /// The player's `Dimension` (0 without a player).
    pub player_dimension: i32,
    /// blake3 of the `level.dat` tree `SaveOldDir.loadWorldInfo` reads.
    pub level_dat: String,
    /// Every file: path in the world folder, length, blake3 of the bytes.
    pub files: Vec<(String, u64, String)>,
    /// The region files checked (`region/…`, `DIM-1/region/…`).
    pub regions: Vec<String>,
    /// Every chunk, by dimension (0 then -1), region file name and index.
    pub chunks: Vec<ChunkDigest>,
}

impl WorldDigest {
    /// The digest as JSON (the `export_world` dev action's report).
    pub fn to_json(&self) -> Value {
        json!({
            "level_name": self.level_name,
            "seed": self.seed,
            "time": self.time,
            "player_pos": self.player_pos,
            "player_dimension": self.player_dimension,
            "level_dat": self.level_dat,
            "files": self.files.iter().map(|(p, n, h)| json!({"path": p, "len": n, "blake3": h})).collect::<Vec<_>>(),
            "regions": self.regions,
            "chunks": self.chunks.iter().map(|c| json!({
                "dimension": c.dimension, "x": c.x, "z": c.z,
                "blocks": c.blocks, "data": c.data, "skylight": c.skylight,
                "blocklight": c.blocklight, "heightmap": c.heightmap, "nbt": c.nbt,
            })).collect::<Vec<_>>(),
        })
    }
}

/// What a successful export did.
#[derive(Clone, Debug)]
pub struct ExportReport {
    /// The zip's file name.
    pub path: PathBuf,
    /// Files in it.
    pub files: usize,
    /// Their bytes, unpacked.
    pub bytes: u64,
    /// The digest of the world.
    pub digest: WorldDigest,
}

impl ExportReport {
    /// The report as JSON.
    pub fn to_json(&self) -> Value {
        json!({
            "path": self.path.display().to_string(),
            "files": self.files,
            "bytes": self.bytes,
            "regions": self.digest.regions.len(),
            "chunks": self.digest.chunks.len(),
            "digest": self.digest.to_json(),
        })
    }
}

fn hex(bytes: &[u8]) -> String {
    blake3::hash(bytes).to_hex().to_string()
}

/// The `level.dat` tree `SaveHandler.loadWorldInfo` uses: `level.dat`, or
/// `level.dat_old` when that is missing or does not decode
/// (SaveHandler.java:81-107).
fn level_dat_tree(storage: &mut dyn Storage) -> Option<(String, Tag)> {
    for name in ["level.dat", "level.dat_old"] {
        let Ok(Some(bytes)) = storage.read(&path_join(STAGE, name)) else {
            continue;
        };
        if world_info_from_level_dat(&bytes).is_ok()
            && let Ok(t) = mc_sim::save::mc_nbt::read_gzip(&bytes)
        {
            return Some(t);
        }
    }
    None
}

fn corrupt(path: impl Into<String>, reason: impl std::fmt::Display) -> ExportError {
    ExportError::Corrupt {
        path: path.into(),
        reason: reason.to_string(),
    }
}

/// Validates a world given as its files (module docs) and returns its digest.
pub fn world_digest(files: &[(String, Vec<u8>)]) -> Result<WorldDigest, ExportError> {
    let mut st = MemoryStorage::default();
    for (r, bytes) in files {
        st.write(&path_join(STAGE, r), bytes)
            .map_err(|e| ExportError::Read(format!("{r}: {e}")))?;
    }
    // D5: level.dat and every id (the import's scan).
    validate(&mut st, STAGE).map_err(|r| {
        ExportError::Refused(match r {
            // The path inside the world folder, not the staging prefix.
            ImportRefusal::Unreadable { path, reason } => ImportRefusal::Unreadable {
                path: rel(&path).to_string(),
                reason,
            },
            other => other,
        })
    })?;
    let (root_name, root) = level_dat_tree(&mut st)
        .ok_or_else(|| corrupt(path_join(STAGE, "level.dat"), "does not decode"))?;
    let level_dat = hex(&mc_sim::save::mc_nbt::write_named(&root_name, &root)
        .map_err(|e| corrupt(path_join(STAGE, "level.dat"), format!("{e:?}")))?);

    let store: SharedSaveStore = SaveStore::shared(Box::new(st), Box::new(FixedClock(0)));
    // SaveOldDir writes session.lock: into the in-memory copy only.
    let mut handler = SaveOldDir::new(store.clone(), "", STAGE)
        .map_err(|e| corrupt(path_join(STAGE, "session.lock"), e))?;
    let info = handler.load_world_info().ok_or_else(|| {
        corrupt(
            path_join(STAGE, "level.dat"),
            "SaveOldDir.loadWorldInfo returns null",
        )
    })?;
    if info.save_version != MCREGION_VERSION {
        return Err(corrupt(
            path_join(STAGE, "level.dat"),
            format!(
                "save version {} is not McRegion ({MCREGION_VERSION}); pre-McRegion worlds are not supported (deferred)",
                info.save_version
            ),
        ));
    }
    let player_pos = match &info.player_tag {
        Some(Tag::Compound(p)) => match p.get("Pos") {
            Some(Tag::List { items, .. }) if items.len() == 3 => match items.as_slice() {
                [Tag::Double(x), Tag::Double(y), Tag::Double(z)] => Some([*x, *y, *z]),
                _ => None,
            },
            _ => None,
        },
        _ => None,
    };
    let mut digest = WorldDigest {
        level_name: info.level_name.clone(),
        seed: info.random_seed,
        time: info.world_time,
        player_pos,
        player_dimension: info.dimension,
        level_dat,
        files: files
            .iter()
            .map(|(p, b)| (p.clone(), b.len() as u64, hex(b)))
            .collect(),
        regions: Vec::new(),
        chunks: Vec::new(),
    };

    // The loading constructor (World.java:149-208), as the Tier S
    // `world_read` opens a save; the chunks are loaded one by one and
    // dropped again.
    let mut world = World::new_from_save(
        Box::new(handler),
        &info.level_name,
        0,
        None,
        WorldEnvironment {
            rand_seed: 0,
            field_9437_g: 0,
            lock_timestamp: 0,
        },
    );
    for (dimension, sub, chunk_dir) in [
        (0, "region", STAGE.to_string()),
        (-1, "DIM-1/region", path_join(STAGE, "DIM-1")),
    ] {
        let rdir = path_join(STAGE, sub);
        let mut names: Vec<String> = store
            .borrow_mut()
            .storage
            .list(&rdir)
            .unwrap_or_default()
            .into_iter()
            .filter(|n| n.ends_with(".mcr"))
            .collect();
        names.sort();
        let mut loader = McRegionChunkLoader::new(store.clone(), &chunk_dir);
        for name in names {
            let path = path_join(&rdir, &name);
            digest.regions.push(rel(&path).to_string());
            let bytes = store
                .borrow_mut()
                .storage
                .read(&path)
                .map_err(|e| corrupt(path.as_str(), e))?
                .unwrap_or_default();
            // r.<x>.<z>.mcr (RegionFileCache.java:20-21); `validate` refused
            // any other name.
            let parts: Vec<&str> = name.split('.').collect();
            let (rx, rz) = match parts.as_slice() {
                ["r", x, z, "mcr"] => (
                    x.parse::<i32>().map_err(|e| corrupt(path.as_str(), e))?,
                    z.parse::<i32>().map_err(|e| corrupt(path.as_str(), e))?,
                ),
                _ => return Err(corrupt(path.as_str(), "not a region file name")),
            };
            // Read-only, on a scratch copy (opening may pad the file,
            // RegionFile.java:36-52).
            let mut scratch = MemoryStorage::default();
            scratch
                .write(&path, &bytes)
                .map_err(|e| corrupt(path.as_str(), e))?;
            let region =
                RegionFile::open(&mut scratch, &path).map_err(|e| corrupt(path.as_str(), e))?;
            for i in 0..1024 {
                let (lx, lz) = (i & 31, i >> 5);
                if !region.has_chunk(lx, lz) {
                    continue;
                }
                let (x, z) = (rx * 32 + lx, rz * 32 + lz);
                let at = |m: &dyn std::fmt::Display| format!("chunk ({x}, {z}): {m}");
                let raw = region
                    .get_chunk_data_input_stream(lx, lz)
                    .map_err(|e| corrupt(path.as_str(), at(&e)))?
                    .ok_or_else(|| {
                        corrupt(
                            path.as_str(),
                            at(&"listed in the header but unreadable (past the end of the file, or a bad length or version)"),
                        )
                    })?;
                let (nbt_name, tree) = mc_sim::save::mc_nbt::read_named(&raw)
                    .map_err(|e| corrupt(path.as_str(), at(&format!("{e:?}"))))?;
                let nbt = hex(&mc_sim::save::mc_nbt::write_named(&nbt_name, &tree)
                    .map_err(|e| corrupt(path.as_str(), at(&format!("{e:?}"))))?);
                let loaded = loader
                    .load_chunk(&mut world, x, z)
                    .map_err(|e| corrupt(path.as_str(), at(&e)))?
                    .ok_or_else(|| {
                        corrupt(
                            path.as_str(),
                            at(&"McRegionChunkLoader.loadChunk returns null (no Level or Blocks)"),
                        )
                    })?;
                let a = mc_sim::golden::ChunkArrays::of(&loaded.chunk);
                digest.chunks.push(ChunkDigest {
                    dimension,
                    x,
                    z,
                    blocks: hex(a.blocks),
                    data: hex(a.data),
                    skylight: hex(a.skylight),
                    blocklight: hex(a.blocklight),
                    heightmap: hex(a.heightmap),
                    nbt,
                });
                discard(&mut world, loaded);
            }
        }
    }
    Ok(digest)
}

/// The export as the game runs it: the open world is saved first when it is
/// the one exported (`World.saveWorld(true, null)`, World.java:278-291), the
/// region-file cache is flushed (`SaveConverterMcRegion.flushCache`,
/// SaveConverterMcRegion.java:49-51), then the world is handed to the player
/// as a zip ([`crate::world_zip`]). The world's files must have been made
/// ready ([`platform::read_world_files`]).
pub fn export_from_game(game: &mut Game, name: &str) -> Result<ExportReport, ExportError> {
    if game.world_dir.as_deref() == Some(name)
        && let Some(w) = game.the_world.as_mut()
    {
        w.try_save_world(true)
            .map_err(|e| ExportError::Save(e.to_string()))?;
    }
    game.save_loader.flush_cache();
    platform::export_world(&game.store, name)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::zip_files::Files;
    use mc_sim::save::{RegionFileCache, TagType};
    use std::collections::BTreeMap;
    use std::path::Path;

    /// The files of the world folder `root`, by path in it, sorted.
    #[allow(clippy::disallowed_methods)]
    pub(crate) fn read_tree(root: &Path) -> Files {
        let mut out = Files::new();
        let mut dirs = vec![root.to_path_buf()];
        while let Some(dir) = dirs.pop() {
            for entry in std::fs::read_dir(&dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    dirs.push(path);
                } else {
                    let rel = path.strip_prefix(root).unwrap().to_str().unwrap();
                    out.push((rel.replace('\\', "/"), std::fs::read(&path).unwrap()));
                }
            }
        }
        out.sort();
        out
    }

    /// A gzip `level.dat` with a player at `pos`.
    fn level_dat(name: &str, pos: [f64; 3]) -> Vec<u8> {
        let mut player = BTreeMap::new();
        player.insert(
            "Pos".to_string(),
            Tag::List {
                elem: TagType::Double,
                items: pos.iter().map(|&v| Tag::Double(v)).collect(),
            },
        );
        let mut info = mc_sim::world::info::WorldInfo::new(123, name);
        info.save_version = MCREGION_VERSION;
        let data = info.get_nbt_tag_compound_with_player(Some(Tag::Compound(player)), 0);
        let mut root = BTreeMap::new();
        root.insert("Data".to_string(), Tag::Compound(data));
        mc_sim::save::mc_nbt::write_gzip("", &Tag::Compound(root)).unwrap()
    }

    /// A chunk compound at `(x, z)` with stone at the bottom and block
    /// `id` at local (1, 64, 1).
    fn chunk_nbt(x: i32, z: i32, id: u8) -> Vec<u8> {
        let mut blocks = vec![0u8; 32768];
        for i in 0..256usize {
            blocks[(i >> 4) << 11 | (i & 15) << 7] = 1;
        }
        blocks[1 << 11 | 1 << 7 | 64] = id;
        let mut level = BTreeMap::new();
        level.insert("xPos".to_string(), Tag::Int(x));
        level.insert("zPos".to_string(), Tag::Int(z));
        level.insert("LastUpdate".to_string(), Tag::Long(7));
        level.insert("Blocks".to_string(), Tag::ByteArray(blocks));
        level.insert("Data".to_string(), Tag::ByteArray(vec![0; 16384]));
        level.insert("SkyLight".to_string(), Tag::ByteArray(vec![0xff; 16384]));
        level.insert("BlockLight".to_string(), Tag::ByteArray(vec![0; 16384]));
        level.insert("HeightMap".to_string(), Tag::ByteArray(vec![1; 256]));
        level.insert("TerrainPopulated".to_string(), Tag::Byte(1));
        for k in ["Entities", "TileEntities"] {
            level.insert(
                k.to_string(),
                Tag::List {
                    elem: TagType::Compound,
                    items: vec![],
                },
            );
        }
        let mut root = BTreeMap::new();
        root.insert("Level".to_string(), Tag::Compound(level));
        mc_sim::save::mc_nbt::write_named("", &Tag::Compound(root)).unwrap()
    }

    /// A world with chunks (0, 0) and (1, 0) in `r.0.0.mcr`, (−1, −1) of the
    /// nether in `DIM-1`, and the player at `pos`; `bad` is the block id at
    /// (1, 64, 1) of chunk (1, 0).
    fn make_world(name: &str, bad: u8, pos: [f64; 3]) -> Files {
        let mut st = MemoryStorage::default();
        st.write("level.dat", &level_dat(name, pos)).unwrap();
        st.write("session.lock", &[0, 0, 0, 0, 0, 0, 0, 1]).unwrap();
        let mut cache = RegionFileCache::new();
        for (dir, x, z, id) in [("W", 0, 0, 4), ("W", 1, 0, bad), ("W/DIM-1", -1, -1, 87)] {
            cache
                .write_chunk(&mut st, dir, x, z, &chunk_nbt(x, z, id), 1)
                .unwrap();
        }
        let blobs = st.blobs.into_iter();
        blobs
            .map(|(p, b)| (p.strip_prefix("W/").unwrap_or(&p).to_string(), b))
            .collect()
    }

    const POS: [f64; 3] = [8.5, 66.62, -3.5];

    #[test]
    fn digests_a_good_world() {
        let d = world_digest(&make_world("Good", 4, POS)).unwrap();
        assert_eq!(d.chunks.len(), 3);
        assert_eq!(d.regions, ["region/r.0.0.mcr", "DIM-1/region/r.-1.-1.mcr"]);
        assert_eq!(d.player_pos, Some(POS));
        assert_eq!(d.seed, 123);
        assert_eq!(d.files.len(), 4);
        // The loaded arrays: block 4 at (1, 64, 1) of chunk (0, 0).
        let c00 = &d.chunks[0];
        assert_eq!((c00.dimension, c00.x, c00.z), (0, 0, 0));
        let mut blocks = vec![0u8; 32768];
        for i in 0..256usize {
            blocks[(i >> 4) << 11 | (i & 15) << 7] = 1;
        }
        blocks[1 << 11 | 1 << 7 | 64] = 4;
        assert_eq!(c00.blocks, hex(&blocks));
        assert_eq!(d.chunks[2].dimension, -1);
    }

    /// Beta 1.7.3 writes and reads a NaN `Pos` without a check.
    #[test]
    fn a_nan_player_position_is_no_problem() {
        let d = world_digest(&make_world("Nan", 4, [f64::NAN, 66.62, -3.5])).unwrap();
        let [x, y, _] = d.player_pos.unwrap();
        assert!(x.is_nan());
        assert_eq!(y, 66.62);
    }

    #[test]
    fn rel_strips_the_staging_folder() {
        assert_eq!(
            rel(&path_join(STAGE, "region/r.0.0.mcr")),
            "region/r.0.0.mcr"
        );
        assert_eq!(rel("region/r.0.0.mcr"), "region/r.0.0.mcr");
        // Only a whole leading component.
        let longer = format!("{STAGE}x/level.dat");
        assert_eq!(rel(&longer), longer);
    }

    #[test]
    fn refuses_an_unknown_block_id() {
        let e = world_digest(&make_world("Modded", 200, POS)).unwrap_err();
        let ExportError::Refused(ImportRefusal::UnknownBlock { id, location, .. }) = &e else {
            panic!("{e}");
        };
        assert_eq!(*id, 200);
        assert_eq!(location.to_string(), "chunk (1, 0)");
    }

    #[test]
    fn refuses_a_truncated_region_file() {
        let mut files = make_world("Trunc", 4, POS);
        // Header plus the first chunk's sector only: chunk (1, 0) now lies
        // past the end (vanilla's reader returns null; the import's scan
        // skips it).
        let region = files.iter_mut().find(|(p, _)| p == "region/r.0.0.mcr");
        region.unwrap().1.truncate(3 * 4096);
        let mut st = MemoryStorage::default();
        for (p, b) in &files {
            st.write(&format!("w/{p}"), b).unwrap();
        }
        assert_eq!(validate(&mut st, "w"), Ok(()));
        let e = world_digest(&files).unwrap_err();
        let ExportError::Corrupt { path, reason } = &e else {
            panic!("{e}");
        };
        assert_eq!(path, &path_join(STAGE, "region/r.0.0.mcr"));
        assert!(
            reason.starts_with("chunk (1, 0): listed in the header"),
            "{reason}"
        );
        assert!(
            e.to_string().contains("region/r.0.0.mcr: chunk (1, 0)"),
            "{e}"
        );
    }

    #[test]
    fn refuses_a_missing_level_dat() {
        let mut files = make_world("NoLevel", 4, POS);
        files.retain(|(p, _)| p != "level.dat");
        assert_eq!(
            world_digest(&files).unwrap_err(),
            ExportError::Refused(ImportRefusal::Unreadable {
                path: "level.dat".into(),
                reason: "missing".into()
            })
        );
    }

    /// The reference testWorld when present (never committed, D8).
    #[test]
    fn the_reference_test_world_when_present() {
        let tw = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../.reference/mc_b1.7.3-world/testWorld");
        if !tw.exists() {
            return;
        }
        let d = world_digest(&read_tree(&tw)).unwrap();
        assert_eq!(d.seed, 123);
        assert!(d.chunks.len() > 100, "{}", d.chunks.len());
    }
}
