//! Keeping the cache folder small. Everything in it can be made again.
use qedit_core::paths;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

struct Item {
    path: PathBuf,
    bytes: u64,
    used: SystemTime,
}

/// Every file or folder in the parts of the cache (sounds, thumbnails, proxies ...), as one item each.
fn items(root: &Path) -> Vec<Item> {
    let list =
        |p: &Path| fs::read_dir(p).into_iter().flatten().flatten().map(|e| e.path()).collect::<Vec<_>>();
    fn weigh(p: &Path, list: &dyn Fn(&Path) -> Vec<PathBuf>) -> (u64, SystemTime) {
        let Ok(m) = fs::metadata(p) else { return (0, SystemTime::UNIX_EPOCH) };
        let own = m.modified().unwrap_or(SystemTime::UNIX_EPOCH);
        if m.is_dir() {
            let inside = list(p)
                .iter()
                .map(|q| weigh(q, list))
                .fold((0, None), |(n, t), (b, u)| (n + b, t.max(Some(u))));
            (inside.0, inside.1.unwrap_or(own))
        } else {
            (m.len(), own)
        }
    }
    list(root)
        .iter()
        .filter(|p| p.is_dir())
        .flat_map(|p| list(p))
        .map(|path| {
            let (bytes, used) = weigh(&path, &list);
            Item { path, bytes, used }
        })
        .collect()
}

/// False if it is in use at the moment.
fn remove(item: &Item) -> bool {
    // a folder with an open file in it can't be renamed, so nothing gets half deleted
    let mut name = item.path.file_name().unwrap_or_default().to_os_string();
    if !item.path.extension().is_some_and(|e| e == "old") {
        name.push(".old");
    }
    let old = item.path.with_file_name(name);
    if fs::rename(&item.path, &old).is_err() {
        return false;
    }
    let done = if old.is_dir() { fs::remove_dir_all(&old) } else { fs::remove_file(&old) };
    done.is_ok()
}

/// Bytes in the cache. Goes through all files, so not something for the interface's own thread.
pub fn cache_size() -> u64 {
    items(&paths::cache_dir()).iter().map(|i| i.bytes).sum()
}

/// Deletes what was not used for the longest time until the cache is no bigger than `limit`. Leaves
/// alone what was used in the last ten minutes. Gives back the bytes that are left.
pub fn limit_cache(limit: u64) -> u64 {
    limit_folder(&paths::cache_dir(), limit, Duration::from_secs(600))
}

/// Deletes everything that isn't in use; gives back the bytes that are left.
pub fn clear_cache() -> u64 {
    limit_folder(&paths::cache_dir(), 0, Duration::ZERO)
}

pub(crate) fn limit_folder(root: &Path, limit: u64, young: Duration) -> u64 {
    let mut all = items(root);
    // proxies take the longest to make: they stay a month longer than the rest
    let bonus = |i: &Item| {
        Duration::from_secs(if i.path.parent().is_some_and(|p| p.ends_with("proxies")) {
            30 * 86_400
        } else {
            0
        })
    };
    all.sort_by_key(|i| i.used + bonus(i));
    let mut total: u64 = all.iter().map(|i| i.bytes).sum();
    for i in &all {
        let leftover = i.path.extension().is_some_and(|e| e == "old");
        if total <= limit && !leftover {
            continue;
        }
        if (leftover || i.used.elapsed().unwrap_or_default() >= young) && remove(i) {
            total -= i.bytes;
        }
    }
    total
}

/// Notes that a file of the cache is still needed.
pub(crate) fn touch(file: &Path) {
    let _ = fs::File::options().append(true).open(file).and_then(|f| f.set_modified(SystemTime::now()));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_oldest_goes_first() {
        let dir = tempfile::tempdir().unwrap();
        let make = |name: &str, bytes: usize, age: u64| {
            let p = dir.path().join(name);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(&p, vec![0; bytes]).unwrap();
            let f = fs::File::options().append(true).open(&p).unwrap();
            f.set_modified(SystemTime::now() - Duration::from_secs(age)).unwrap();
        };
        make("pcm/a/0000.pcm", 500, 9000);
        make("pcm/a/used", 0, 1000);
        make("pcm/b/0000.pcm", 400, 5000);
        make("art/c", 300, 7000);
        make("proxies/d.mp4", 200, 8000);
        let left = || {
            let mut v: Vec<_> =
                items(dir.path()).iter().map(|i| i.path.file_name().unwrap().to_owned()).collect();
            v.sort();
            v
        };
        let young = Duration::from_secs(600);
        assert_eq!(limit_folder(dir.path(), 2000, young), 1400);
        assert_eq!(limit_folder(dir.path(), 1100, young), 1100);
        assert_eq!(left(), ["a", "b", "d.mp4"]); // c was the oldest
        let open = fs::File::open(dir.path().join("pcm/b/0000.pcm")).unwrap();
        assert_eq!(limit_folder(dir.path(), 0, Duration::ZERO), 400); // b is in use
        assert_eq!(left(), ["b"]);
        assert!(dir.path().join("pcm/b/0000.pcm").exists());
        drop(open);
        assert_eq!(limit_folder(dir.path(), 0, Duration::ZERO), 0);
    }
}
