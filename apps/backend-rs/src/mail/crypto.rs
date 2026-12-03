//! Cifra das senhas das caixas de e-mail (AES-256-GCM, nonce aleatório de 12 bytes na frente).

use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce};
use base64::engine::general_purpose::STANDARD;
use base64::Engine as _;
use rand::RngCore;

const NONCE_LEN: usize = 12;

pub fn encrypt(key: &[u8; 32], plain: &str) -> Result<String, String> {
    let cipher = Aes256Gcm::new_from_slice(key).map_err(|e| e.to_string())?;
    let mut nonce = [0u8; NONCE_LEN];
    rand::thread_rng().fill_bytes(&mut nonce);
    let ct = cipher.encrypt(Nonce::from_slice(&nonce), plain.as_bytes()).map_err(|_| "falha ao cifrar".to_string())?;
    let mut out = nonce.to_vec();
    out.extend_from_slice(&ct);
    Ok(STANDARD.encode(out))
}

pub fn decrypt(key: &[u8; 32], enc: &str) -> Result<String, String> {
    let raw = STANDARD.decode(enc.as_bytes()).map_err(|_| "segredo corrompido".to_string())?;
    if raw.len() <= NONCE_LEN {
        return Err("segredo corrompido".into());
    }
    let (nonce, ct) = raw.split_at(NONCE_LEN);
    let cipher = Aes256Gcm::new_from_slice(key).map_err(|e| e.to_string())?;
    let plain = cipher.decrypt(Nonce::from_slice(nonce), ct).map_err(|_| "chave errada ou segredo adulterado".to_string())?;
    String::from_utf8(plain).map_err(|_| "segredo corrompido".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: [u8; 32] = [7u8; 32];

    #[test]
    fn roundtrip_and_unique_nonce() {
        let a = encrypt(&KEY, "senha de app 123").unwrap();
        let b = encrypt(&KEY, "senha de app 123").unwrap();
        assert_ne!(a, b);
        assert_eq!(decrypt(&KEY, &a).unwrap(), "senha de app 123");
    }

    #[test]
    fn wrong_key_or_tamper_fails() {
        let a = encrypt(&KEY, "x").unwrap();
        assert!(decrypt(&[8u8; 32], &a).is_err());
        let mut raw = STANDARD.decode(&a).unwrap();
        let last = raw.len() - 1;
        raw[last] ^= 1;
        assert!(decrypt(&KEY, &STANDARD.encode(raw)).is_err());
        assert!(decrypt(&KEY, "curto").is_err());
    }
}
