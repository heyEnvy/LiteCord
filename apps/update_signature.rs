/// The public half of LiteCord's update key. A download is installed only
/// with a `.sig` made with its secret half (`litecord-sign` in apps/setup,
/// kept on the maintainer's PC): publishing a release on GitHub, the
/// account's or a stolen login's, isn't enough to put code on every installed
/// LiteCord. (RustCord's key was here once: LiteCord never takes updates
/// signed by it.)
const UPDATE_KEY: Option<[u8; 32]> = Some([
    0x92, 0x00, 0x44, 0xe4, 0xf4, 0xcf, 0x7e, 0x7b, 0x05, 0xed, 0x7a, 0x2f, 0x18, 0x77, 0x27, 0xe7,
    0xfb, 0xac, 0x3c, 0xd1, 0x43, 0xaf, 0xea, 0xec, 0x01, 0x50, 0xc0, 0x27, 0xaa, 0x6f, 0x97, 0xea,
]);

/// What an installer's signature covers: its version and its SHA-256
/// (lowercase hex), so a signed installer can't be published again as
/// another version. `litecord-sign` signs the same text.
fn update_message(version: &str, sha256: &str) -> String {
    format!("LiteCordSetup {version} {sha256}")
}

/// Whether `signature` (a `.sig` file: 128 hex digits) is `key`'s signature
/// of `version`'s installer with this SHA-256.
fn signed_by(key: Option<&[u8; 32]>, version: &str, sha256: &str, signature: &str) -> bool {
    use ed25519_dalek::{Signature, VerifyingKey};
    let Some(key) = key else { return false };
    let signature = signature.trim();
    if signature.len() != 128 || !signature.is_ascii() {
        return false;
    }
    let mut bytes = [0u8; 64];
    for (i, byte) in bytes.iter_mut().enumerate() {
        let Ok(b) = u8::from_str_radix(&signature[i * 2..i * 2 + 2], 16) else { return false };
        *byte = b;
    }
    let Ok(key) = VerifyingKey::from_bytes(key) else { return false };
    key.verify_strict(update_message(version, sha256).as_bytes(), &Signature::from_bytes(&bytes)).is_ok()
}
