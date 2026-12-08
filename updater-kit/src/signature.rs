use crate::Result;
use base64::{engine::general_purpose::STANDARD, Engine};
use minisign_verify::{PublicKey, Signature};

const UPDATE_KEY: &str = include_str!("../update.pub");

fn unwrap_tauri(encoded: &[u8]) -> Result<String> {
    let decoded = STANDARD.decode(std::str::from_utf8(encoded)?.trim())?;
    Ok(String::from_utf8(decoded)?)
}

fn decode_key(encoded: &str) -> Result<PublicKey> {
    if encoded.trim().is_empty() {
        return Err("update public key is not configured".into());
    }
    Ok(PublicKey::decode(&unwrap_tauri(encoded.as_bytes())?)?)
}

pub(super) fn embedded_key() -> Result<PublicKey> {
    decode_key(UPDATE_KEY)
}

pub(super) fn verify(key: &PublicKey, feed: &[u8], signature: &[u8]) -> Result<()> {
    let signature = Signature::decode(&unwrap_tauri(signature)?)?;
    Ok(key.verify(feed, &signature, false)?)
}

/// Verify the exact published bytes against the key compiled into PoroL.
pub fn verify_feed_signature(feed: &[u8], signature: &[u8]) -> Result<()> {
    verify(&embedded_key()?, feed, signature)
}

#[cfg(test)]
mod tests {
    use super::*;

    // RFC 8032 section 7.1 test vectors 1 and 2, wrapped in Tauri's format.
    // Both fixtures use the same minisign key ID to exercise signature validation.
    const KEY: &str = include_str!("../tests/fixtures/test.pub");
    const OTHER_KEY: &str = include_str!("../tests/fixtures/other.pub");
    const FEED: &[u8] = include_bytes!("../tests/fixtures/latest.json");
    const SIG: &[u8] = include_bytes!("../tests/fixtures/latest.json.sig");

    #[test]
    fn accepts_signed_feed() {
        verify(&decode_key(KEY).unwrap(), FEED, SIG).unwrap();
    }

    #[test]
    fn rejects_modified_feed() {
        let mut modified = FEED.to_vec();
        modified.push(b' ');
        assert!(verify(&decode_key(KEY).unwrap(), &modified, SIG).is_err());
    }

    #[test]
    fn rejects_other_key() {
        assert!(verify(&decode_key(OTHER_KEY).unwrap(), FEED, SIG).is_err());
    }

    // Output of `tauri signer sign` with a discarded throwaway key.
    #[test]
    fn accepts_real_tauri_signature() {
        let key = decode_key(include_str!("../tests/fixtures/tauri.pub")).unwrap();
        let feed = include_bytes!("../tests/fixtures/tauri.json");
        let signature = include_bytes!("../tests/fixtures/tauri.json.sig");
        verify(&key, feed, signature).unwrap();
        assert!(verify(&decode_key(KEY).unwrap(), feed, signature).is_err());
    }

    #[test]
    fn embedded_key_is_valid() {
        embedded_key().unwrap();
    }

    #[test]
    fn rejects_empty_key() {
        assert!(decode_key("").is_err());
    }
}
