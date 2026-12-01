//! Web Push encryption (RFC 8291, aes128gcm) and VAPID signing (RFC 8292).
// Task 3 wires this module into the CLI; until then nothing calls it.
#![allow(dead_code)]

use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes128Gcm, Nonce};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use hkdf::Hkdf;
use p256::ecdh::diffie_hellman;
use p256::ecdsa::{Signature, SigningKey, signature::Signer};
use p256::elliptic_curve::sec1::ToEncodedPoint;
use p256::{PublicKey, SecretKey};
use rand_core::{OsRng, RngCore};
use sha2::Sha256;

pub const VAPID_EXP_SECS: u64 = 43200;
pub const RECORD_SIZE: u32 = 4096;

pub fn b64url_encode(bytes: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(bytes)
}

pub fn b64url_decode(s: &str) -> Result<Vec<u8>, String> {
    URL_SAFE_NO_PAD
        .decode(s.trim().trim_end_matches('='))
        .map_err(|e| format!("base64 tidak valid: {e}"))
}

pub struct VapidKey(SigningKey);

fn point_bytes(key: &PublicKey) -> Vec<u8> {
    key.to_encoded_point(false).as_bytes().to_vec()
}

impl VapidKey {
    pub fn generate() -> Self {
        Self(SigningKey::random(&mut OsRng))
    }

    pub fn from_private_b64(s: &str) -> Result<Self, String> {
        let bytes = b64url_decode(s)?;
        if bytes.len() != 32 {
            return Err("kunci privat harus 32 byte".to_string());
        }
        SigningKey::from_slice(&bytes)
            .map(Self)
            .map_err(|_| "kunci privat tidak valid".to_string())
    }

    pub fn private_b64(&self) -> String {
        b64url_encode(&self.0.to_bytes())
    }

    pub fn public_b64(&self) -> String {
        b64url_encode(self.0.verifying_key().to_encoded_point(false).as_bytes())
    }

    /// `vapid t=<jwt>, k=<public key>` for the `Authorization` header.
    pub fn auth_header(&self, endpoint: &str, sub: &str, now_secs: u64) -> Result<String, String> {
        let (scheme, rest) = endpoint
            .split_once("://")
            .ok_or("endpoint tidak valid: tidak ada skema")?;
        let host = rest.split(['/', '?', '#']).next().unwrap_or("");
        if scheme.is_empty() || host.is_empty() {
            return Err("endpoint tidak valid".to_string());
        }
        let claims = serde_json::json!({
            "aud": format!("{scheme}://{host}"),
            "exp": now_secs + VAPID_EXP_SECS,
            "sub": sub,
        });
        let header = serde_json::json!({"typ": "JWT", "alg": "ES256"});
        let signing_input = format!(
            "{}.{}",
            b64url_encode(header.to_string().as_bytes()),
            b64url_encode(claims.to_string().as_bytes())
        );
        let sig: Signature = self.0.sign(signing_input.as_bytes());
        Ok(format!(
            "vapid t={signing_input}.{}, k={}",
            b64url_encode(&sig.to_bytes()),
            self.public_b64()
        ))
    }
}

/// Content-encryption key and nonce for one record (RFC 8291 section 3.4).
fn key_schedule(
    ecdh: &[u8],
    auth_secret: &[u8],
    salt: &[u8],
    ua_public: &[u8],
    as_public: &[u8],
) -> Result<([u8; 16], [u8; 12]), String> {
    let mut info = b"WebPush: info\0".to_vec();
    info.extend_from_slice(ua_public);
    info.extend_from_slice(as_public);
    let mut ikm = [0u8; 32];
    Hkdf::<Sha256>::new(Some(auth_secret), ecdh)
        .expand(&info, &mut ikm)
        .map_err(|_| "HKDF gagal".to_string())?;

    let prk = Hkdf::<Sha256>::new(Some(salt), &ikm);
    let mut cek = [0u8; 16];
    let mut nonce = [0u8; 12];
    prk.expand(b"Content-Encoding: aes128gcm\0", &mut cek)
        .and_then(|_| prk.expand(b"Content-Encoding: nonce\0", &mut nonce))
        .map_err(|_| "HKDF gagal".to_string())?;
    Ok((cek, nonce))
}

pub fn encrypt(plaintext: &[u8], ua_public: &[u8], auth_secret: &[u8]) -> Result<Vec<u8>, String> {
    let mut as_private = [0u8; 32];
    loop {
        OsRng.fill_bytes(&mut as_private);
        if SecretKey::from_slice(&as_private).is_ok() {
            break;
        }
    }
    let mut salt = [0u8; 16];
    OsRng.fill_bytes(&mut salt);
    encrypt_with(plaintext, ua_public, auth_secret, &as_private, &salt)
}

pub fn encrypt_with(
    plaintext: &[u8],
    ua_public: &[u8],
    auth_secret: &[u8],
    as_private: &[u8; 32],
    salt: &[u8; 16],
) -> Result<Vec<u8>, String> {
    if auth_secret.len() != 16 {
        return Err("rahasia auth harus 16 byte".to_string());
    }
    if plaintext.len() + 1 + 16 > RECORD_SIZE as usize {
        return Err("pesan terlalu besar".to_string());
    }
    let ua_key = PublicKey::from_sec1_bytes(ua_public)
        .map_err(|_| "kunci publik HP tidak valid".to_string())?;
    let as_secret =
        SecretKey::from_slice(as_private).map_err(|_| "kunci efemeral tidak valid".to_string())?;
    let as_public = point_bytes(&as_secret.public_key());
    let ecdh = diffie_hellman(as_secret.to_nonzero_scalar(), ua_key.as_affine());
    let (cek, nonce) = key_schedule(
        ecdh.raw_secret_bytes(),
        auth_secret,
        salt,
        &point_bytes(&ua_key),
        &as_public,
    )?;

    let mut record = plaintext.to_vec();
    record.push(0x02);
    let ciphertext = Aes128Gcm::new_from_slice(&cek)
        .map_err(|_| "kunci AES tidak valid".to_string())?
        .encrypt(&Nonce::from(nonce), record.as_slice())
        .map_err(|_| "enkripsi gagal".to_string())?;

    let mut body = salt.to_vec();
    body.extend_from_slice(&RECORD_SIZE.to_be_bytes());
    body.push(as_public.len() as u8);
    body.extend_from_slice(&as_public);
    body.extend_from_slice(&ciphertext);
    Ok(body)
}

/// Test helper: the phone's side of `encrypt`, used by the sender's unit tests.
#[cfg(test)]
pub fn decrypt(body: &[u8], ua_private: &[u8; 32], auth_secret: &[u8]) -> Result<Vec<u8>, String> {
    if body.len() < 21 {
        return Err("isi pesan terlalu pendek".to_string());
    }
    let salt = &body[..16];
    let id_len = body[20] as usize;
    if body.len() < 21 + id_len {
        return Err("isi pesan terlalu pendek".to_string());
    }
    let as_public = &body[21..21 + id_len];
    let ciphertext = &body[21 + id_len..];

    let ua_secret =
        SecretKey::from_slice(ua_private).map_err(|_| "kunci privat tidak valid".to_string())?;
    let as_key = PublicKey::from_sec1_bytes(as_public)
        .map_err(|_| "kunci publik pengirim tidak valid".to_string())?;
    let ecdh = diffie_hellman(ua_secret.to_nonzero_scalar(), as_key.as_affine());
    let (cek, nonce) = key_schedule(
        ecdh.raw_secret_bytes(),
        auth_secret,
        salt,
        &point_bytes(&ua_secret.public_key()),
        as_public,
    )?;
    let mut record = Aes128Gcm::new_from_slice(&cek)
        .map_err(|_| "kunci AES tidak valid".to_string())?
        .decrypt(&Nonce::from(nonce), ciphertext)
        .map_err(|_| "dekripsi gagal".to_string())?;
    match record.iter().rposition(|&b| b != 0) {
        Some(i) if record[i] == 0x02 => {
            record.truncate(i);
            Ok(record)
        }
        _ => Err("pembatas record tidak ditemukan".to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use p256::ecdsa::{Signature, VerifyingKey, signature::Verifier};

    const PLAINTEXT: &[u8] = b"When I grow up, I want to be a watermelon";
    const AUTH: &str = "BTBZMqHH6r4Tts7J_aSIgg";
    const UA_PRIVATE: &str = "q1dXpw3UpT5VOmu_cf_v6ih07Aems3njxI-JWgLcM94";
    const UA_PUBLIC: &str =
        "BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4";
    const AS_PRIVATE: &str = "yfWPiYE-n46HLnH0KqZOF1fJJU3MYrct3AELtAQ-oRw";
    const SALT: &str = "DGv6ra1nlYgDCS1FRnbzlw";
    const BODY: &str = "DGv6ra1nlYgDCS1FRnbzlwAAEABBBP4z9KsN6nGRTbVYI_c7VJSPQTBtkgcy27mlmlMoZIIgDll6e3vCYLocInmYWAmS6TlzAC8wEqKK6PBru3jl7A_yl95bQpu6cVPTpK4Mqgkf1CXztLVBSt2Ks3oZwbuwXPXLWyouBWLVWGNWQexSgSxsj_Qulcy4a-fN";

    fn arr<const N: usize>(s: &str) -> [u8; N] {
        b64url_decode(s).unwrap().try_into().unwrap()
    }

    #[test]
    fn rfc8291_example_matches() {
        let out = encrypt_with(
            PLAINTEXT,
            &b64url_decode(UA_PUBLIC).unwrap(),
            &b64url_decode(AUTH).unwrap(),
            &arr(AS_PRIVATE),
            &arr(SALT),
        )
        .unwrap();
        assert_eq!(out, b64url_decode(BODY).unwrap());
    }

    #[test]
    fn decrypt_inverts_rfc_example() {
        let out = decrypt(
            &b64url_decode(BODY).unwrap(),
            &arr(UA_PRIVATE),
            &b64url_decode(AUTH).unwrap(),
        )
        .unwrap();
        assert_eq!(out, PLAINTEXT);
    }

    #[test]
    fn b64url_accepts_padding() {
        let a = b64url_decode("BTBZMqHH6r4Tts7J_aSIgg").unwrap();
        let b = b64url_decode("BTBZMqHH6r4Tts7J_aSIgg==").unwrap();
        assert_eq!(a, b);
        assert_eq!(a.len(), 16);
        assert!(!b64url_encode(&a).contains('='));
    }

    #[test]
    fn encrypt_fresh_salt_and_length() {
        let ua = b64url_decode(UA_PUBLIC).unwrap();
        let auth = b64url_decode(AUTH).unwrap();
        let a = encrypt(PLAINTEXT, &ua, &auth).unwrap();
        let b = encrypt(PLAINTEXT, &ua, &auth).unwrap();
        assert_ne!(a[..16], b[..16]);
        assert_eq!(a.len(), 86 + PLAINTEXT.len() + 1 + 16);
    }

    #[test]
    fn encrypt_rejects_bad_keys() {
        let ua = b64url_decode(UA_PUBLIC).unwrap();
        let auth = b64url_decode(AUTH).unwrap();
        assert!(encrypt(PLAINTEXT, &ua[..64], &auth).is_err());
        assert!(encrypt(PLAINTEXT, &ua, &auth[..15]).is_err());
    }

    #[test]
    fn private_key_roundtrip() {
        let k = VapidKey::generate();
        let k2 = VapidKey::from_private_b64(&k.private_b64()).unwrap();
        assert_eq!(k2.public_b64(), k.public_b64());
    }

    #[test]
    fn private_key_rejects_wrong_length() {
        assert!(VapidKey::from_private_b64(&b64url_encode(&[7u8; 31])).is_err());
        assert!(VapidKey::from_private_b64(&b64url_encode(&[7u8; 33])).is_err());
        assert!(VapidKey::from_private_b64(&b64url_encode(&[7u8; 32])).is_ok());
    }

    #[test]
    fn vapid_header_verifies() {
        let k = VapidKey::generate();
        let h = k
            .auth_header(
                "https://fcm.googleapis.com/fcm/send/abc",
                "https://daendells.github.io/kabar/",
                1_000_000,
            )
            .unwrap();
        let rest = h.strip_prefix("vapid t=").unwrap();
        let (jwt, key) = rest.split_once(", k=").unwrap();
        assert_eq!(key, k.public_b64());

        let parts: Vec<&str> = jwt.split('.').collect();
        assert_eq!(parts.len(), 3);
        let header: serde_json::Value =
            serde_json::from_slice(&b64url_decode(parts[0]).unwrap()).unwrap();
        assert_eq!(header, serde_json::json!({"typ": "JWT", "alg": "ES256"}));
        let claims: serde_json::Value =
            serde_json::from_slice(&b64url_decode(parts[1]).unwrap()).unwrap();
        assert_eq!(claims["aud"], "https://fcm.googleapis.com");
        assert_eq!(claims["exp"], 1_043_200);
        assert_eq!(claims["sub"], "https://daendells.github.io/kabar/");

        let sig_bytes = b64url_decode(parts[2]).unwrap();
        assert_eq!(sig_bytes.len(), 64);
        let sig = Signature::from_slice(&sig_bytes).unwrap();
        let vk = VerifyingKey::from_sec1_bytes(&b64url_decode(key).unwrap()).unwrap();
        let signed = format!("{}.{}", parts[0], parts[1]);
        vk.verify(signed.as_bytes(), &sig).unwrap();

        assert!(k.auth_header("no-scheme", "x", 0).is_err());
    }
}
