use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

#[must_use]
pub fn tree_digest(files: &BTreeMap<PathBuf, Vec<u8>>) -> String {
    let mut entries: Vec<(String, String)> = files
        .iter()
        .map(|(path, bytes)| (normalize(path), hex(&Sha256::digest(bytes)[..])))
        .collect();
    entries.sort_by(|(a, _), (b, _)| a.as_bytes().cmp(b.as_bytes()));
    let mut joined = String::new();
    for (rel, file_hash) in entries {
        let _ = write!(joined, "{rel}\n{file_hash}\n");
    }
    hex(&Sha256::digest(joined.as_bytes())[..])
}

fn normalize(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

fn hex(digest: &[u8]) -> String {
    let mut out = String::with_capacity(digest.len() * 2);
    for byte in digest {
        let _ = write!(out, "{byte:02x}");
    }
    out
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::path::PathBuf;

    use super::tree_digest;

    fn sample() -> BTreeMap<PathBuf, Vec<u8>> {
        let mut files = BTreeMap::new();
        files.insert(PathBuf::from("a.txt"), b"hello".to_vec());
        files.insert(PathBuf::from("b/c.txt"), b"world".to_vec());
        files
    }

    #[test]
    fn insertion_order_is_irrelevant() {
        let mut reordered = BTreeMap::new();
        reordered.insert(PathBuf::from("b/c.txt"), b"world".to_vec());
        reordered.insert(PathBuf::from("a.txt"), b"hello".to_vec());
        assert_eq!(tree_digest(&sample()), tree_digest(&reordered));
    }

    #[test]
    fn path_separator_spelling_is_irrelevant() {
        let mut backslash = BTreeMap::new();
        backslash.insert(PathBuf::from("a.txt"), b"hello".to_vec());
        backslash.insert(PathBuf::from("b\\c.txt"), b"world".to_vec());
        assert_eq!(tree_digest(&sample()), tree_digest(&backslash));
    }

    #[test]
    fn changed_byte_changes_digest() {
        let mut changed = sample();
        changed.insert(PathBuf::from("a.txt"), b"hellp".to_vec());
        assert_ne!(tree_digest(&sample()), tree_digest(&changed));
    }

    #[test]
    fn fixed_vector_matches_hand_computed_digest() {
        assert_eq!(
            tree_digest(&sample()),
            "2bf4cb951b38e0babb6e106e978a1dee513d77d38c2127f67559738a6f6d605e"
        );
    }
}
