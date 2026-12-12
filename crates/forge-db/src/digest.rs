//! 语句集指纹：SHA-256(JSON.stringify(语句数组)) 的 Rust 等价实现。

use std::fmt::Write as _;

use sha2::{Digest, Sha256};

/// 语句数组的指纹，与参照 JS 实现逐字节一致：
/// `serde_json::to_string(&[String])` 与 `JSON.stringify(string[])` 同形
/// （无空格分隔、非 ASCII 原样输出、控制字符与引号转义规则相同）。
#[must_use]
pub fn digest_of(statements: &[String]) -> String {
    // Vec<String> 的序列化不会失败，缺省分支仅为类型闭合。
    let json = serde_json::to_string(statements).unwrap_or_default();
    let mut hasher = Sha256::new();
    hasher.update(json.as_bytes());
    let finalized = hasher.finalize();
    let mut hex = String::with_capacity(finalized.len() * 2);
    for byte in finalized {
        let _ = write!(hex, "{byte:02x}");
    }
    hex
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::pedantic)]
mod tests {
    use super::digest_of;

    #[test]
    fn golden_vectors_match_js_json_stringify() {
        assert_eq!(
            digest_of(&["a".to_owned()]),
            "0eb5b8d6f81bc677da8a08567cc4fa9a06a57e9ec8da85ed73a7f62727996002"
        );
        assert_eq!(
            digest_of(&["abc".to_owned()]),
            "02f393ea9358560882c1fe797bf99d600aa4643a68276d8e3d714d1c4f19aecc"
        );
        assert_eq!(
            digest_of(&["CREATE TABLE t(x);".to_owned()]),
            "2c4dcafb597af7bab0eeff2592501c11e4c8a450dbcfaf52d01f401362480bf5"
        );
        assert_eq!(
            digest_of(&["one".to_owned(), "two".to_owned()]),
            "33688af4ac8c7316a90560422a92d5cd66fff0de701f56a962e61b10734ed79c"
        );
    }

    #[test]
    fn deterministic_and_order_sensitive() {
        let first = vec!["s1".to_owned(), "s2".to_owned()];
        let second = vec!["s2".to_owned(), "s1".to_owned()];
        assert_eq!(digest_of(&first), digest_of(&first));
        assert_ne!(digest_of(&first), digest_of(&second));
    }
}
