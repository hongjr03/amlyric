//! Exact native artwork resource → uniquely identified local library → checked image.
//! No network, song lookup, database writes or directory-wide recursive scans.
use crate::playback::NativeArtwork;
use rusqlite::{Connection, OpenFlags, limits::Limit};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use windows::Win32::{
    System::Com::CoTaskMemFree,
    UI::Shell::{FOLDERID_LocalAppData, FOLDERID_Music, KF_FLAG_DEFAULT, SHGetKnownFolderPath},
};
const MAX_LIBRARIES: usize = 32;
const MAX_IMAGE: u64 = 4 * 1024 * 1024;

fn known_folder(id: &windows::core::GUID) -> Option<PathBuf> {
    unsafe {
        let value = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).ok()?;
        let result = value.to_string().ok().map(PathBuf::from);
        CoTaskMemFree(Some(value.0.cast()));
        result
    }
}
fn roots() -> Option<Vec<PathBuf>> {
    let parent = known_folder(&FOLDERID_Music)?.join("Apple Music");
    let mut roots = Vec::new();
    // Deliberately bounded; custom library locations outside Music remain a miss.
    // Reading one extra entry detects truncation instead of accepting a partial set.
    for (index, entry) in fs::read_dir(parent).ok()?.enumerate() {
        if index >= 256 {
            return None;
        }
        let entry = entry.ok()?;
        let path = entry.path();
        if path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("musiclibrary"))
            && path.is_dir()
        {
            roots.push(path.canonicalize().ok()?);
            if roots.len() > MAX_LIBRARIES {
                return None;
            }
        }
    }
    roots.sort();
    roots.dedup();
    Some(roots)
}
fn header(root: &Path) -> Option<[u8; 160]> {
    let path = root.join("Library.musicdb").canonicalize().ok()?;
    if path.parent()? != root {
        return None;
    }
    let mut source = fs::File::open(&path).ok()?;
    let mut bytes = [0; 160];
    source.read_exact(&mut bytes).ok()?;
    // Structural check only: the format tag, the header size and a numeric
    // version string. Pinning the exact build would break on every upgrade.
    let version = bytes[16..32].split(|b| *b == 0).next()?;
    if bytes[..4] != *b"hfma"
        || u32::from_le_bytes(bytes[4..8].try_into().ok()?) != 160
        || version.is_empty()
        || !version.iter().all(|b| b.is_ascii_digit() || *b == b'.')
    {
        return None;
    }
    Some(bytes)
}
fn library_id(header: &[u8; 160]) -> u64 {
    u64::from_le_bytes(header[48..56].try_into().unwrap())
}

pub(super) fn load(key: &NativeArtwork) -> Option<Vec<u8>> {
    let libraries = roots().unwrap_or_default();
    let agent =
        if matches!(key.library_id, 1 | 2) && crate::playback::native::package_caches_verified() {
            known_folder(&FOLDERID_LocalAppData).map(|local| {
                local
                    .join("Packages")
                    .join(crate::playback::native::PACKAGE_FAMILY)
                    .join("LocalCache/Local/Apple/AMPLibraryAgent")
            })
        } else {
            None
        };
    load_with_roots(key, &libraries, agent.as_deref())
}
fn load_with_roots(
    key: &NativeArtwork,
    roots: &[PathBuf],
    agent: Option<&Path>,
) -> Option<Vec<u8>> {
    if let Some(agent) = agent {
        let name = match key.library_id {
            1 => "Store_1",
            2 => "Radio_2",
            _ => return load_from(key, roots),
        };
        // Do not accept a conflicting user library in a reserved namespace.
        if roots
            .iter()
            .any(|root| header(root).is_some_and(|head| library_id(&head) == key.library_id))
        {
            return None;
        }
        let parent = agent.canonicalize().ok()?;
        let root = parent.join(name).canonicalize().ok()?;
        if root.parent()? != parent {
            return None;
        }
        return read_image(key, &root);
    }
    load_from(key, roots)
}
fn load_from(key: &NativeArtwork, roots: &[PathBuf]) -> Option<Vec<u8>> {
    // Defense in depth: protocol resource keys cannot introduce path/SQL syntax.
    let valid = NativeArtwork::parse(&format!(
        "amp-artwork-id://{}.dbid/{}_1.1",
        key.library_id, key.artwork_id
    ))?;
    if valid != *key {
        return None;
    }
    let mut matching = roots.iter().filter_map(|root| {
        let head = header(root)?;
        (library_id(&head) == key.library_id).then_some((root, head))
    });
    let (root, original_header) = matching.next()?;
    if matching.next().is_some() {
        return None;
    }
    let bytes = read_image(key, root)?;
    if header(root)? != original_header {
        return None;
    }
    Some(bytes)
}
fn read_image(key: &NativeArtwork, root: &Path) -> Option<Vec<u8>> {
    let valid = NativeArtwork::parse(&format!(
        "amp-artwork-id://{}.dbid/{}_1.1",
        key.library_id, key.artwork_id
    ))?;
    if valid != *key {
        return None;
    }
    let index = root.join("artwork.sqlite").canonicalize().ok()?;
    if index.parent()? != root {
        return None;
    }
    let mut connection = Connection::open_with_flags(
        index,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .ok()?;
    connection.busy_timeout(Duration::from_millis(50)).ok()?;
    connection.pragma_update(None, "query_only", true).ok()?;
    connection
        .pragma_update(None, "trusted_schema", false)
        .ok()?;
    connection
        .set_limit(Limit::SQLITE_LIMIT_LENGTH, 1024 * 1024)
        .ok()?;
    let deadline = Instant::now() + Duration::from_millis(150);
    connection
        .progress_handler(1000, Some(move || Instant::now() > deadline))
        .ok()?;
    let mut statement = connection.prepare("SELECT size_kind,extension,image_hash,width,height,status FROM cache_items WHERE artwork_id=?1 LIMIT 9").ok()?;
    let records = statement
        .query_map([&key.artwork_id], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, i64>(3)?,
                row.get::<_, i64>(4)?,
                row.get::<_, i64>(5)?,
            ))
        })
        .ok()?;
    let mut candidates = Vec::new();
    for record in records {
        let (kind, extension, hash, width, height, status) = record.ok()?;
        if candidates.len() >= 8 {
            return None;
        }
        candidates.push((kind, extension, hash, width, height, status));
    }
    // Prefer the largest supported existing image. Every accepted file is hash-bound.
    candidates.sort_by_key(|(_, _, _, w, h, _)| std::cmp::Reverse(w.saturating_mul(*h)));
    for (kind, extension, expected, width, height, status) in candidates {
        if status != 1
            || !(0..=32).contains(&kind)
            || !(1..=2048).contains(&width)
            || !(1..=2048).contains(&height)
            || !matches!(extension.as_str(), "jpeg" | "jpg" | "png")
            || expected.len() != 64
            || !expected.bytes().all(|b| b.is_ascii_hexdigit())
        {
            continue;
        }
        let directory = root.join("artwork").canonicalize().ok()?;
        if directory.parent()? != root {
            return None;
        }
        let path = directory.join(format!("{}_sk{kind}.{extension}", key.artwork_id));
        let Ok(path) = path.canonicalize() else {
            continue;
        };
        if path.parent() != Some(directory.as_path()) {
            continue;
        }
        let Ok(mut file) = fs::File::open(path) else {
            continue;
        };
        let before = file.metadata().ok()?;
        if before.len() == 0 || before.len() > MAX_IMAGE {
            continue;
        }
        let mut bytes = Vec::new();
        file.by_ref()
            .take(MAX_IMAGE + 1)
            .read_to_end(&mut bytes)
            .ok()?;
        let after = file.metadata().ok()?;
        if bytes.len() as u64 != before.len()
            || before.len() != after.len()
            || before.modified().ok()? != after.modified().ok()?
            || !format!("{:X}", Sha256::digest(&bytes)).eq_ignore_ascii_case(&expected)
            || !(bytes.starts_with(b"\xff\xd8\xff") || bytes.starts_with(b"\x89PNG\r\n\x1a\n"))
        {
            continue;
        }
        return Some(bytes);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture(base: &Path, id: u64) -> PathBuf {
        let root = base.join(format!("{id}.musiclibrary"));
        fs::create_dir_all(root.join("artwork")).unwrap();
        let mut head = [0; 160];
        head[..4].copy_from_slice(b"hfma");
        head[4..8].copy_from_slice(&160u32.to_le_bytes());
        head[16..25].copy_from_slice(b"1.7.0.155");
        head[48..56].copy_from_slice(&id.to_le_bytes());
        fs::write(root.join("Library.musicdb"), head).unwrap();
        let db = Connection::open(root.join("artwork.sqlite")).unwrap();
        db.execute_batch("CREATE TABLE cache_items(artwork_id TEXT,size_kind INTEGER,extension TEXT,image_hash TEXT,width INTEGER,height INTEGER,status INTEGER)").unwrap();
        root.canonicalize().unwrap()
    }
    #[test]
    fn native_store_uri_reads_headerless_store_cache_without_music_library() {
        let temp = std::env::temp_dir().join(format!("amlyric-store-test-{}", std::process::id()));
        let root = temp.join("Store_1");
        fs::create_dir_all(root.join("artwork")).unwrap();
        let key = NativeArtwork {
            library_id: 1,
            artwork_id: "3CC3BF0D-32C4-4C4B-88F7-7C62636D580E".into(),
        };
        let bytes = b"\xff\xd8\xffstore fixture";
        fs::write(
            root.join("artwork")
                .join(format!("{}_sk1.jpeg", key.artwork_id)),
            bytes,
        )
        .unwrap();
        let db = Connection::open(root.join("artwork.sqlite")).unwrap();
        db.execute_batch("CREATE TABLE cache_items(artwork_id TEXT,size_kind INTEGER,extension TEXT,image_hash TEXT,width INTEGER,height INTEGER,status INTEGER)").unwrap();
        db.execute(
            "INSERT INTO cache_items VALUES(?1,1,'jpeg',?2,800,800,1)",
            rusqlite::params![key.artwork_id, format!("{:X}", Sha256::digest(bytes))],
        )
        .unwrap();
        drop(db);
        let result = load_with_roots(&key, &[], Some(&temp));
        assert_eq!(
            result,
            Some(bytes.to_vec()),
            "the current URI's dbid=1 must resolve Store_1, which has no Library.musicdb"
        );
        let mut wrong = key.clone();
        wrong.library_id = 2;
        assert!(
            load_with_roots(&wrong, &[], Some(&temp)).is_none(),
            "Store pixels cannot serve a Radio URI"
        );
        wrong.artwork_id = "../escape".into();
        assert!(load_with_roots(&wrong, &[], Some(&temp)).is_none());
        fs::rename(&root, temp.join("Radio_2")).unwrap();
        wrong.artwork_id = key.artwork_id.clone();
        assert_eq!(
            load_with_roots(&wrong, &[], Some(&temp)),
            Some(bytes.to_vec())
        );
        assert!(load_with_roots(&key, &[], Some(&temp)).is_none());
        fs::remove_dir_all(&temp).unwrap();
    }
    #[test]
    fn exact_library_uuid_hash_and_conflict_checks() {
        let temp =
            std::env::temp_dir().join(format!("amlyric-artwork-test-{}", std::process::id()));
        fs::create_dir_all(&temp).unwrap();
        let root = fixture(&temp, 42);
        let other = fixture(&temp, 43);
        let key = NativeArtwork {
            library_id: 42,
            artwork_id: "874F2145-5D3F-47ED-81AC-797D092DC321".into(),
        };
        let bytes = b"\xff\xd8\xfffixture";
        let image = root
            .join("artwork")
            .join(format!("{}_sk1.jpeg", key.artwork_id));
        fs::write(&image, bytes).unwrap();
        let db = Connection::open(root.join("artwork.sqlite")).unwrap();
        db.execute(
            "INSERT INTO cache_items VALUES(?1,1,'jpeg',?2,600,600,1)",
            rusqlite::params![key.artwork_id, format!("{:X}", Sha256::digest(bytes))],
        )
        .unwrap();
        drop(db);
        assert_eq!(
            load_from(&key, &[other.clone(), root.clone()]),
            Some(bytes.to_vec())
        );
        assert!(load_from(&key, &[other]).is_none());
        fs::write(&image, b"\xff\xd8\xffchanged").unwrap();
        assert!(load_from(&key, std::slice::from_ref(&root)).is_none());
        fs::write(&image, bytes).unwrap();
        let conflict = temp.join("conflict.musiclibrary");
        fs::create_dir_all(&conflict).unwrap();
        fs::copy(
            root.join("Library.musicdb"),
            conflict.join("Library.musicdb"),
        )
        .unwrap();
        assert!(load_from(&key, &[root.clone(), conflict.canonicalize().unwrap()]).is_none());
        let mut invalid = key.clone();
        invalid.artwork_id = "../wrong".into();
        assert!(load_from(&invalid, std::slice::from_ref(&root)).is_none());
        fs::write(root.join("Library.musicdb"), b"unknown format").unwrap();
        assert!(load_from(&key, &[root]).is_none());
        fs::remove_dir_all(temp).unwrap();
    }
}
