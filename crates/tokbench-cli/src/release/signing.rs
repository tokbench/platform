use crate::error::{CliError, CliResult};
use ed25519_dalek::{Signature, Signer, SigningKey, Verifier, VerifyingKey};
use rand::rngs::OsRng;
use sha2::{Digest, Sha256};
use std::fs;
use std::path::Path;

pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(bytes);
    hex::encode(h.finalize())
}

pub fn generate_keypair(out_dir: &Path) -> CliResult<(String, String)> {
    fs::create_dir_all(out_dir).map_err(|e| CliError::new(format!("mkdir failed: {e}")))?;
    let signing = SigningKey::generate(&mut OsRng);
    let verifying = signing.verifying_key();
    let priv_hex = hex::encode(signing.to_bytes());
    let pub_hex = hex::encode(verifying.to_bytes());
    fs::write(out_dir.join("tokbench_signing.key"), &priv_hex)
        .map_err(|e| CliError::new(format!("write private key failed: {e}")))?;
    fs::write(out_dir.join("tokbench_signing.pub"), &pub_hex)
        .map_err(|e| CliError::new(format!("write public key failed: {e}")))?;
    Ok((priv_hex, pub_hex))
}

pub fn sign_bytes(bytes: &[u8], priv_hex: &str) -> CliResult<String> {
    let raw = hex::decode(priv_hex.trim())
        .map_err(|e| CliError::new(format!("invalid privkey hex: {e}")))?;
    let arr: [u8; 32] = raw
        .try_into()
        .map_err(|_| CliError::new("privkey must be 32 bytes"))?;
    let signing = SigningKey::from_bytes(&arr);
    let sig = signing.sign(bytes);
    Ok(hex::encode(sig.to_bytes()))
}

pub fn verify_bytes(bytes: &[u8], pub_hex: &str, sig_hex: &str) -> CliResult<()> {
    let praw = hex::decode(pub_hex.trim())
        .map_err(|e| CliError::new(format!("invalid pubkey hex: {e}")))?;
    let parr: [u8; 32] = praw
        .try_into()
        .map_err(|_| CliError::new("pubkey must be 32 bytes"))?;
    let vkey = VerifyingKey::from_bytes(&parr)
        .map_err(|e| CliError::new(format!("invalid Ed25519 pubkey: {e}")))?;

    let sraw = hex::decode(sig_hex.trim())
        .map_err(|e| CliError::new(format!("invalid sig hex: {e}")))?;
    let sarr: [u8; 64] = sraw
        .try_into()
        .map_err(|_| CliError::new("signature must be 64 bytes"))?;
    let sig = Signature::from_bytes(&sarr);

    vkey.verify(bytes, &sig).map_err(|_| {
        CliError::new("Ed25519 signature verification FAILED — refusing to dlopen untrusted binary")
    })
}
