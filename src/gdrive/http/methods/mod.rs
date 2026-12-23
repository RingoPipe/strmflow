mod delete;
mod get;
mod patch;
mod post;

pub(in crate::gdrive) use post::UnrestrictedPostOptions;

use crate::gdrive::HubInner;
use crate::models::GoogleAccount;
use anyhow::{bail, Result};

impl HubInner {
    pub(super) fn ensure_drive_write_allowed(&self, acc: &GoogleAccount, url: &str) -> Result<()> {
        // Drive read-only lock only guards Google Drive write endpoints; never block GCP IAM or Org Group APIs.
        if acc.read_only_lock && url.starts_with(&self.api_url("/drive/")) {
            bail!(
                "账号 '{}' 已开启只读保护，禁止向 Google Drive 写入或修改权限。请先在账号管理中关闭只读保护或换绑读写账号。",
                acc.name
            );
        }
        Ok(())
    }
}
