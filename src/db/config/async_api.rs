use crate::db::Database;
use crate::models::AppConfig;
use anyhow::Result;

#[allow(dead_code)]
impl Database {
    pub async fn reload_config(&self) -> Result<AppConfig> {
        self.run_blocking_write(|db| db.reload_config()).await
    }

    pub async fn save_config(&self, cfg: &AppConfig) -> Result<()> {
        let cfg = cfg.clone();
        self.run_blocking_write(move |db| db.save_config(&cfg))
            .await
    }

    pub async fn update_config<T, F>(&self, mutate: F) -> Result<(AppConfig, T)>
    where
        T: Send + 'static,
        F: FnOnce(&mut AppConfig) -> Result<T> + Send + 'static,
    {
        self.run_blocking_write(move |db| db.update_config(mutate))
            .await
    }

    pub async fn update_config_if_changed<T, F>(&self, mutate: F) -> Result<(AppConfig, T)>
    where
        T: Send + 'static,
        F: FnOnce(&mut AppConfig) -> Result<(bool, T)> + Send + 'static,
    {
        self.run_blocking_write(move |db| db.update_config_if_changed(mutate))
            .await
    }

    pub async fn get_kv(&self, key: &str) -> Result<Option<String>> {
        let key = key.to_string();
        self.run_blocking(move |db| db.get_kv(&key)).await
    }

    pub async fn set_kv(&self, key: &str, val: &str) -> Result<()> {
        let key = key.to_string();
        let val = val.to_string();
        self.run_blocking_write(move |db| db.set_kv(&key, &val))
            .await
    }
}
