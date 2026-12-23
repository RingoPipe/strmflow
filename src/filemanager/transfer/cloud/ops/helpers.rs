use crate::db::BlockingReadDb;
use crate::models::{DriveRecord, GoogleAccount};
use anyhow::{anyhow, Result};

pub(super) fn load_drive_and_account(
    db: &BlockingReadDb,
    drive_id: &str,
) -> Result<(DriveRecord, GoogleAccount)> {
    let drive = db
        .get_drive(drive_id)?
        .ok_or_else(|| anyhow!("网盘不存在"))?;
    let acc = db
        .get_account(&drive.account_id)?
        .ok_or_else(|| anyhow!("未找到网盘绑定账号"))?;
    Ok((drive, acc))
}
