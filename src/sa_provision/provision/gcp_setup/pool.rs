use crate::models::{
    AccountPool, PoolScheduleStrategy, SaProvisionRunReport, SaProvisionRunReq, SaProvisionStepLog,
};
use crate::sa_provision::SaProvisionService;
use anyhow::Result;
use chrono::Utc;
use uuid::Uuid;

impl SaProvisionService {
    pub(super) async fn attach_created_sas_to_pool(
        &self,
        req: &SaProvisionRunReq,
        project_id: &str,
        created_ids: &[String],
        report: &mut SaProvisionRunReport,
    ) -> Result<()> {
        if !req.pool_id.trim().is_empty() {
            let Some(mut pool) = self.db.get_pool(req.pool_id.trim()).await? else {
                return Ok(());
            };
            for cid in created_ids {
                if !pool.account_ids.contains(cid) {
                    pool.account_ids.push(cid.clone());
                }
            }
            self.db.upsert_pool(&pool).await?;
            report.pool_id = pool.id.clone();
            report.steps.push(SaProvisionStepLog {
                stage: "pool".into(),
                ok: true,
                message: format!(
                    "已将 {} 个新 SA 并入号池「{}」",
                    created_ids.len(),
                    pool.name
                ),
            });
            return Ok(());
        }

        let pool_name = if req.new_pool_name.trim().is_empty() {
            format!("自动SA池 · {}", project_id)
        } else {
            req.new_pool_name.trim().to_string()
        };
        let pool = AccountPool {
            id: format!("pool-{}", Uuid::new_v4().simple()),
            name: pool_name.clone(),
            description: format!(
                "由全自动 SA 向导在项目 {} 创建（{} 个 SA）",
                project_id,
                created_ids.len()
            ),
            account_ids: created_ids.to_vec(),
            strategy: PoolScheduleStrategy::LeastInflight,
            max_concurrency: 0,
            cooldown_base_secs: 15,
            created_at: Utc::now(),
        };
        self.db.upsert_pool(&pool).await?;
        report.pool_id = pool.id.clone();
        report.steps.push(SaProvisionStepLog {
            stage: "pool".into(),
            ok: true,
            message: format!(
                "已新建号池「{}」并纳入 {} 个 SA",
                pool_name,
                created_ids.len()
            ),
        });
        Ok(())
    }
}
