mod backoff;
mod refresh;
mod state;

pub(in crate::gdrive) use state::{
    AuthBackoffState, CachedSigningKey, CachedToken, DEFAULT_TOKEN_TTL_SECS,
};
#[cfg(test)]
pub(in crate::gdrive) use state::{MAX_TOKEN_TTL_SECS, TOKEN_EXPIRY_SAFETY_MARGIN_SECS};

use super::super::{ControlledTokenOutcome, RequestAbortCtx};
use super::GdriveAuthClient;
use crate::models::GoogleAccount;
use anyhow::{bail, Result};
use state::credential_fingerprint;
use std::time::{Duration, Instant};

impl GdriveAuthClient<'_> {
    /// Pre-seeds a cached OAuth access token for an account so integration tests can exercise
    /// Drive HTTP serialization, pagination, and retry paths without external OAuth signing.
    pub fn seed_access_token(&self, account_id: &str, access_token: &str) {
        self.inner.tokens.write().insert(
            account_id.to_string(),
            CachedToken::new(
                access_token.to_string(),
                Instant::now(),
                Duration::from_secs(DEFAULT_TOKEN_TTL_SECS),
            ),
        );
    }

    pub async fn get_access_token(
        &self,
        acc: &GoogleAccount,
        force_refresh: bool,
    ) -> Result<String> {
        match self
            .get_access_token_controlled(acc, force_refresh, None)
            .await?
        {
            ControlledTokenOutcome::Token(token) => Ok(token),
            ControlledTokenOutcome::Aborted(_) => bail!("OAuth2 令牌刷新已取消"),
        }
    }

    pub(in crate::gdrive) async fn get_access_token_controlled(
        &self,
        acc: &GoogleAccount,
        force_refresh: bool,
        abort_ctx: Option<RequestAbortCtx<'_>>,
    ) -> Result<ControlledTokenOutcome> {
        if let Some(ctx) = abort_ctx {
            if let Some(reason) = ctx.check_aborted() {
                return Ok(ControlledTokenOutcome::Aborted(reason));
            }
        }
        let now = Instant::now();
        let fingerprint = credential_fingerprint(acc);
        let prev_generation = {
            let tokens = self.inner.tokens.read();
            if !force_refresh {
                if let Some(tok) = tokens.get(&acc.id) {
                    if tok.is_fresh(now) && tok.matches_fingerprint(fingerprint) {
                        return Ok(ControlledTokenOutcome::Token(tok.access_token.clone()));
                    }
                }
            }
            tokens
                .get(&acc.id)
                .filter(|t| t.matches_fingerprint(fingerprint))
                .map(|t| t.generation)
        };
        Box::pin(self.refresh_access_token_controlled(
            acc,
            force_refresh,
            fingerprint,
            prev_generation,
            abort_ctx,
        ))
        .await
    }
}
