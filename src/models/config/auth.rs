use super::redacted_secret_str;
use serde::{Deserialize, Serialize};
use std::fmt;
use uuid::Uuid;

pub const PASSWORD_HASH_PREFIX: &str = "pbkdf2_sha256$";
#[cfg(not(test))]
const PBKDF2_ITERATIONS: u32 = 100_000;
#[cfg(test)]
const PBKDF2_ITERATIONS: u32 = 1_000;
const MAX_PBKDF2_ITERATIONS: u32 = 1_000_000;
const MAX_PBKDF2_SALT_LEN: usize = 256;
const MAX_PBKDF2_SALT_B64_LEN: usize = (MAX_PBKDF2_SALT_LEN * 4).div_ceil(3);
const PBKDF2_DK_B64_LEN: usize = (32 * 4usize).div_ceil(3);
const INITIAL_PASSWORD_LEN: usize = 24;
const INITIAL_PASSWORD_ALPHABET: &[u8] =
    b"ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz23456789";

pub fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    std::hint::black_box(diff) == 0
}

pub fn mask_email(email: &str) -> String {
    let trimmed = email.trim();
    let Some((local, domain)) = trimmed.split_once('@') else {
        return trimmed.to_string();
    };
    let chars: Vec<char> = local.chars().collect();
    if chars.is_empty() {
        return format!("***@{domain}");
    }
    let masked_local = if chars.len() <= 2 {
        format!("{}***", chars[0])
    } else if chars.len() <= 5 {
        format!("{}***{}", chars[0], chars[chars.len() - 1])
    } else {
        let mut buf = String::with_capacity(local.len() + 3);
        buf.extend(&chars[..3]);
        buf.push_str("***");
        buf.extend(&chars[chars.len() - 2..]);
        buf
    };
    format!("{masked_local}@{domain}")
}

pub fn generate_random_password() -> String {
    use rand::{rngs::OsRng, RngCore};

    let mut out = String::with_capacity(INITIAL_PASSWORD_LEN);
    let mut buf = [0u8; 32];
    let limit =
        (u8::MAX as usize / INITIAL_PASSWORD_ALPHABET.len()) * INITIAL_PASSWORD_ALPHABET.len();
    while out.len() < INITIAL_PASSWORD_LEN {
        OsRng.fill_bytes(&mut buf);
        for &b in &buf {
            if (b as usize) < limit {
                out.push(
                    INITIAL_PASSWORD_ALPHABET[(b as usize) % INITIAL_PASSWORD_ALPHABET.len()]
                        as char,
                );
                if out.len() == INITIAL_PASSWORD_LEN {
                    break;
                }
            }
        }
    }
    out
}

pub(super) fn pbkdf2_hmac_sha256(password: &[u8], salt: &[u8], iterations: u32) -> [u8; 32] {
    use hmac::{Hmac, Mac};
    use sha2::Sha256;

    type HmacSha256 = Hmac<Sha256>;
    let base_mac = HmacSha256::new_from_slice(password).expect("HMAC accepts any key length");
    let mut mac = base_mac.clone();
    mac.update(salt);
    mac.update(&1u32.to_be_bytes());
    let mut u: [u8; 32] = mac.finalize().into_bytes().into();
    let mut out = u;

    for _ in 1..iterations {
        let mut mac = base_mac.clone();
        mac.update(&u);
        u = mac.finalize().into_bytes().into();
        for i in 0..32 {
            out[i] ^= u[i];
        }
    }
    out
}

pub fn is_password_hashed(stored: &str) -> bool {
    stored.starts_with(PASSWORD_HASH_PREFIX)
}

pub fn hash_password(plaintext: &str) -> String {
    use base64::{engine::general_purpose::STANDARD_NO_PAD, Engine};
    use rand::{rngs::OsRng, RngCore};

    let mut salt = [0u8; 16];
    OsRng.fill_bytes(&mut salt);
    let dk = pbkdf2_hmac_sha256(plaintext.as_bytes(), &salt, PBKDF2_ITERATIONS);
    format!(
        "{}{}${}${}",
        PASSWORD_HASH_PREFIX,
        PBKDF2_ITERATIONS,
        STANDARD_NO_PAD.encode(salt),
        STANDARD_NO_PAD.encode(dk)
    )
}

pub fn verify_password(candidate: &str, stored: &str) -> bool {
    use base64::{engine::general_purpose::STANDARD_NO_PAD, Engine};

    if candidate.is_empty() || stored.is_empty() {
        return false;
    }
    if let Some(rest) = stored.strip_prefix(PASSWORD_HASH_PREFIX) {
        let mut parts = rest.split('$');
        let (Some(iter_str), Some(salt_b64), Some(dk_b64), None) =
            (parts.next(), parts.next(), parts.next(), parts.next())
        else {
            return false;
        };
        let Ok(iterations) = iter_str.parse::<u32>() else {
            return false;
        };
        if iterations == 0 || iterations > MAX_PBKDF2_ITERATIONS {
            return false;
        }
        if salt_b64.is_empty()
            || salt_b64.len() > MAX_PBKDF2_SALT_B64_LEN
            || dk_b64.len() != PBKDF2_DK_B64_LEN
        {
            return false;
        }
        let Ok(salt) = STANDARD_NO_PAD.decode(salt_b64) else {
            return false;
        };
        if salt.is_empty() || salt.len() > MAX_PBKDF2_SALT_LEN {
            return false;
        }
        let Ok(expected_dk) = STANDARD_NO_PAD.decode(dk_b64) else {
            return false;
        };
        if expected_dk.len() != 32 {
            return false;
        }
        let derived = pbkdf2_hmac_sha256(candidate.as_bytes(), &salt, iterations);
        constant_time_eq(&derived, &expected_dk)
    } else {
        // Legacy plaintext password compatibility for existing installations.
        constant_time_eq(candidate.as_bytes(), stored.as_bytes())
    }
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuthConfig {
    #[serde(default = "crate::models::default_true")]
    pub enabled: bool,
    #[serde(default = "default_auth_username")]
    pub username: String,
    #[serde(default)]
    pub password: String,
    #[serde(default)]
    pub api_token: String,
}

impl fmt::Debug for AuthConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AuthConfig")
            .field("enabled", &self.enabled)
            .field("username", &self.username)
            .field("password", &redacted_secret_str(&self.password))
            .field("api_token", &redacted_secret_str(&self.api_token))
            .finish()
    }
}

fn default_auth_username() -> String {
    "admin".to_string()
}

impl AuthConfig {
    /// Initializes first-run authentication config.
    /// Uses `STRMFLOW_ADMIN_PASSWORD` when set and non-empty; otherwise generates a
    /// cryptographically random initial password and returns it for one-time startup logging.
    pub fn new_initial_from_env() -> (Self, Option<String>) {
        Self::new_initial_from_password(std::env::var("STRMFLOW_ADMIN_PASSWORD").ok())
    }

    pub(super) fn new_initial_from_password(
        env_password: Option<String>,
    ) -> (Self, Option<String>) {
        let env_password = env_password.filter(|v| !v.trim().is_empty());
        let (hashed_password, generated_password) = match env_password {
            Some(pwd) => (hash_password(&pwd), None),
            None => {
                let pwd = generate_random_password();
                (hash_password(&pwd), Some(pwd))
            }
        };
        (
            Self {
                enabled: true,
                username: default_auth_username(),
                password: hashed_password,
                api_token: Uuid::new_v4().to_string(),
            },
            generated_password,
        )
    }
}

impl Default for AuthConfig {
    fn default() -> Self {
        let initial_password = generate_random_password();
        Self {
            enabled: true,
            username: default_auth_username(),
            password: hash_password(&initial_password),
            api_token: Uuid::new_v4().to_string(),
        }
    }
}
