//! The encryption of a secret on its way between an app and the keyring: the Secret Service's "plain" (none; the bus is
//! private to the session) and "dh-ietf1024-sha256-aes128-cbc-pkcs7" (a Diffie-Hellman exchange, HKDF-SHA256, AES-128-CBC).
use aes::cipher::{block_padding::Pkcs7, BlockDecryptMut, BlockEncryptMut, KeyIvInit};
use hkdf::Hkdf;
use num_bigint::BigUint;
use rand::Rng;
use sha2::Sha256;

pub const PLAIN: &str = "plain";
pub const DH: &str = "dh-ietf1024-sha256-aes128-cbc-pkcs7";

/// The 1024-bit prime of the second Oakley group (RFC 2409), with 2 as the generator.
const PRIME_HEX: &str = "FFFFFFFFFFFFFFFFC90FDAA22168C234C4C6628B80DC1CD129024E088A67CC74020BBEA63B139B22514A08798E3404DDEF9519B3CD3A431B302B0A6DF25F14374FE1356D6D51C245E485B576625E7EC6F44C42E9A637ED6B0BFF5CB6F406B7EDEE386BFB5A899FA5AE9F24117C4B1FE649286651ECE65381FFFFFFFFFFFFFFFF";

fn prime() -> BigUint {
    BigUint::parse_bytes(PRIME_HEX.as_bytes(), 16).expect("the prime")
}
fn padded(n: &BigUint) -> Vec<u8> {
    let b = n.to_bytes_be();
    let mut v = vec![0u8; 128usize.saturating_sub(b.len())];
    v.extend(b);
    v
}

/// How one session encrypts: not at all, or with a key both sides worked out.
#[derive(Clone)]
pub enum Cipher {
    Plain,
    Aes([u8; 16]),
}

impl Cipher {
    /// The service's half of an exchange with the client's public key: (our public key, the cipher).
    pub fn exchange(client_public: &[u8]) -> Option<(Vec<u8>, Cipher)> {
        let p = prime();
        let theirs = BigUint::from_bytes_be(client_public);
        if client_public.is_empty() || client_public.len() > 128 || theirs <= BigUint::from(1u8) || theirs >= &p - 1u8 {
            return None;
        }
        let mut private = [0u8; 128];
        rand::rng().fill(&mut private[..]);
        let private = BigUint::from_bytes_be(&private);
        let public = BigUint::from(2u8).modpow(&private, &p);
        let shared = theirs.modpow(&private, &p);
        Some((padded(&public), Cipher::from_shared(&padded(&shared))))
    }
    fn from_shared(shared: &[u8]) -> Cipher {
        let mut key = [0u8; 16];
        // (no salt, no info, as libsecret does it)
        Hkdf::<Sha256>::new(None, shared).expand(&[], &mut key).expect("16 bytes");
        Cipher::Aes(key)
    }
    /// A secret for the client: (parameters, value).
    pub fn seal(&self, secret: &[u8]) -> (Vec<u8>, Vec<u8>) {
        match self {
            Cipher::Plain => (vec![], secret.to_vec()),
            Cipher::Aes(key) => {
                let iv = rand::random::<[u8; 16]>();
                let value = cbc::Encryptor::<aes::Aes128>::new(key.into(), &iv.into()).encrypt_padded_vec_mut::<Pkcs7>(secret);
                (iv.to_vec(), value)
            }
        }
    }
    /// A secret from the client.
    pub fn open(&self, parameters: &[u8], value: &[u8]) -> Option<Vec<u8>> {
        match self {
            Cipher::Plain => Some(value.to_vec()),
            Cipher::Aes(key) => {
                let iv: [u8; 16] = parameters.try_into().ok()?;
                cbc::Decryptor::<aes::Aes128>::new(key.into(), &iv.into()).decrypt_padded_vec_mut::<Pkcs7>(value).ok()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// A client works out the same key as the service from the public keys alone, and a secret goes through.
    #[test]
    fn both_sides_work_out_the_same_key() {
        let p = prime();
        let client_private = BigUint::from_bytes_be(&rand::random::<[u8; 32]>());
        let client_public = padded(&BigUint::from(2u8).modpow(&client_private, &p));
        let (service_public, service) = Cipher::exchange(&client_public).unwrap();
        let shared = BigUint::from_bytes_be(&service_public).modpow(&client_private, &p);
        let client = Cipher::from_shared(&padded(&shared));
        let (iv, value) = client.seal(b"s3cret \xf0\x9f\x94\x91");
        assert_ne!(value, b"s3cret \xf0\x9f\x94\x91");
        assert_eq!(service.open(&iv, &value).unwrap(), b"s3cret \xf0\x9f\x94\x91");
        assert_eq!(Cipher::Plain.open(&[], b"x").unwrap(), b"x");
        assert!(Cipher::exchange(&[]).is_none() && Cipher::exchange(&[1]).is_none(), "keys that make no sense are refused");
        assert!(service.open(&[0; 3], &value).is_none() && service.open(&iv, &value[..5]).is_none());
    }
}
