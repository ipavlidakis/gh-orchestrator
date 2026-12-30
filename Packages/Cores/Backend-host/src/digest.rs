//! SHA-256, from the TLS provider that the transport already links.

use rustls::crypto::aws_lc_rs::cipher_suite::TLS13_AES_128_GCM_SHA256;

/// The hex digest by which GitHub names the file at `path` in a link to a diff.
pub fn path_digest(path: &str) -> Option<String> {
    let suite = TLS13_AES_128_GCM_SHA256.tls13()?;
    let digest = suite.common.hash_provider.hash(path.as_bytes());
    Some(
        digest
            .as_ref()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::path_digest;

    #[test]
    fn a_path_has_the_digest_of_its_anchor() {
        for (path, digest) in [
            (
                "",
                "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
            ),
            (
                "abc",
                "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
            ),
            (
                "Sources/BranchCache.swift",
                "9cc63da0faec0d8e2fdcfa20b7933c1679cc9968ec45db0d5502025607762328",
            ),
        ] {
            assert_eq!(path_digest(path).as_deref(), Some(digest));
        }
    }
}
