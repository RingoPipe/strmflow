use super::token::CachedSigningKey;
use super::GdriveAuthClient;
use crate::models::GoogleAccount;
use anyhow::{anyhow, bail, Context, Result};
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine as _;
use chrono::Utc;
use rsa::pkcs1v15::SigningKey;
use rsa::pkcs8::DecodePrivateKey;
use rsa::signature::{SignatureEncoding, Signer};
use rsa::RsaPrivateKey;
use serde::Deserialize;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::sync::Arc;

#[derive(Clone, Deserialize)]
pub struct ParsedServiceAccountJson {
    #[serde(default)]
    pub client_email: String,
    #[serde(default)]
    pub private_key: String,
    #[serde(default)]
    pub project_id: String,
    #[serde(default)]
    pub token_uri: String,
    #[serde(default)]
    pub client_id: String,
}

impl std::fmt::Debug for ParsedServiceAccountJson {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ParsedServiceAccountJson")
            .field("client_email", &self.client_email)
            .field(
                "private_key",
                &if self.private_key.is_empty() {
                    ""
                } else {
                    "[REDACTED]"
                },
            )
            .field("project_id", &self.project_id)
            .field("token_uri", &self.token_uri)
            .field("client_id", &self.client_id)
            .finish()
    }
}

pub(super) fn sign_service_account_jwt_with_key(
    signing_key: &SigningKey<Sha256>,
    email: &str,
    scope: &str,
    aud: &str,
    now_unix: i64,
) -> Result<String> {
    let header = URL_SAFE_NO_PAD.encode(r#"{"alg":"RS256","typ":"JWT"}"#);
    let claims = json!({
        "iss": email,
        "scope": scope,
        "aud": aud,
        "iat": now_unix,
        "exp": now_unix.saturating_add(3600),
    });
    let payload = URL_SAFE_NO_PAD.encode(serde_json::to_vec(&claims)?);
    let signing_input = format!("{}.{}", header, payload);
    let sig = signing_key.sign(signing_input.as_bytes());
    let sig_b64 = URL_SAFE_NO_PAD.encode(sig.to_bytes());
    Ok(format!("{}.{}", signing_input, sig_b64))
}

/// Pure-Rust RS256 JWT builder for Google Service Accounts (PKCS#8 PEM).
pub fn sign_service_account_jwt(acc: &GoogleAccount, now_unix: i64) -> Result<String> {
    let email = acc.email.trim();
    let pk_pem = acc.sa_private_key.trim();
    if email.is_empty() || pk_pem.is_empty() {
        bail!("Service Account 缺少 client_email 或 private_key");
    }
    let private_key = RsaPrivateKey::from_pkcs8_pem(pk_pem)
        .context("解析 Service Account PKCS#8 私钥失败，请检查 private_key 格式")?;
    let signing_key = SigningKey::<Sha256>::new(private_key);

    let scope = if acc.read_only_lock {
        "https://www.googleapis.com/auth/drive.readonly"
    } else {
        "https://www.googleapis.com/auth/drive"
    };
    let aud = acc.effective_token_uri();

    sign_service_account_jwt_with_key(&signing_key, email, scope, aud, now_unix)
}

/// Parses one JSON object, a JSON array, or multiple concatenated SA JSON objects.
pub fn parse_service_account_jsons(raw: &str) -> Result<Vec<ParsedServiceAccountJson>> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        bail!("未提供 Service Account JSON 内容");
    }
    let mut results = Vec::new();
    let stream = serde_json::Deserializer::from_str(trimmed).into_iter::<serde_json::Value>();
    for item in stream {
        let val = item.context("Service Account JSON 格式无效")?;
        match val {
            serde_json::Value::Array(arr) => {
                for elem in arr {
                    let parsed: ParsedServiceAccountJson =
                        serde_json::from_value(elem).context("SA 数组条目结构无效")?;
                    if !parsed.client_email.trim().is_empty()
                        && !parsed.private_key.trim().is_empty()
                    {
                        results.push(parsed);
                    }
                }
            }
            serde_json::Value::Object(_) => {
                let parsed: ParsedServiceAccountJson =
                    serde_json::from_value(val).context("SA JSON 字段缺失")?;
                if !parsed.client_email.trim().is_empty() && !parsed.private_key.trim().is_empty() {
                    results.push(parsed);
                }
            }
            _ => {}
        }
    }
    if results.is_empty() {
        bail!("未在输入中解析出有效的 Service Account（需包含 client_email 与 private_key）");
    }
    Ok(results)
}

impl GdriveAuthClient<'_> {
    fn resolve_sa_token_uri(&self, acc: &GoogleAccount) -> Result<String> {
        #[cfg(test)]
        let override_uri = self.inner.test_overrides.read().token_uri_override.clone();
        #[cfg(not(test))]
        let override_uri: Option<String> = None;

        if let Some(u) = override_uri {
            Ok(u)
        } else {
            Ok(crate::models::validate_google_token_uri(&acc.sa_token_uri)
                .map_err(|msg| anyhow!(msg))?
                .to_string())
        }
    }

    async fn build_sa_jwt_assertion(&self, acc: &GoogleAccount, token_uri: &str) -> Result<String> {
        let email = acc.email.trim().to_string();
        let pk_pem = acc.sa_private_key.trim().to_string();
        if email.is_empty() || pk_pem.is_empty() {
            bail!("Service Account 缺少 client_email 或 private_key");
        }
        let key_hash: [u8; 32] = Sha256::digest(pk_pem.as_bytes()).into();
        let cached_key = {
            let keys = self.inner.sa_signing_keys.read();
            keys.get(&acc.id)
                .filter(|k| k.key_hash == key_hash)
                .map(|k| k.signing_key.clone())
        };
        let scope = if acc.read_only_lock {
            "https://www.googleapis.com/auth/drive.readonly"
        } else {
            "https://www.googleapis.com/auth/drive"
        };
        let aud = token_uri.to_string();
        let now_unix = Utc::now().timestamp();

        let (assertion, newly_parsed_key) = tokio::task::spawn_blocking(
            move || -> Result<(String, Option<Arc<SigningKey<Sha256>>>)> {
                let (signing_key, newly_parsed) = if let Some(cached) = cached_key {
                    (cached, None)
                } else {
                    let private_key = RsaPrivateKey::from_pkcs8_pem(&pk_pem)
                        .context("解析 Service Account PKCS#8 私钥失败，请检查 private_key 格式")?;
                    let key = Arc::new(SigningKey::<Sha256>::new(private_key));
                    (key.clone(), Some(key))
                };
                let jwt =
                    sign_service_account_jwt_with_key(&signing_key, &email, scope, &aud, now_unix)?;
                Ok((jwt, newly_parsed))
            },
        )
        .await
        .context("Service Account JWT 签名任务执行失败")??;

        if let Some(signing_key) = newly_parsed_key {
            self.inner.sa_signing_keys.write().insert(
                acc.id.clone(),
                CachedSigningKey {
                    key_hash,
                    signing_key,
                },
            );
        }

        Ok(assertion)
    }

    pub(super) async fn exchange_sa_jwt_token(
        &self,
        client: &reqwest::Client,
        acc: &GoogleAccount,
    ) -> Result<reqwest::Response> {
        let token_uri = self.resolve_sa_token_uri(acc)?;
        let assertion = self.build_sa_jwt_assertion(acc, &token_uri).await?;
        client
            .post(&token_uri)
            .form(&[
                ("grant_type", "urn:ietf:params:oauth:grant-type:jwt-bearer"),
                ("assertion", assertion.as_str()),
            ])
            .send()
            .await
            .map_err(|e| {
                anyhow::Error::new(e.without_url())
                    .context("连接 Google Service Account 令牌端点失败")
            })
    }
}
