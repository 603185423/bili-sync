use std::path::PathBuf;
use std::sync::{Arc, LazyLock};

use anyhow::{Result, bail};
use croner::parser::CronParser;
use itertools::Itertools;
use sea_orm::DatabaseConnection;
use serde::{Deserialize, Serialize};
use validator::Validate;

use crate::bilibili::{Credential, DanmakuOption, FilterOption};
use crate::config::args::ARGS;
use crate::config::default::{
    default_auth_token, default_bind_address, default_collection_path, default_favorite_path, default_submission_path,
    default_time_format,
};
use crate::config::item::{ConcurrentLimit, NFOTimeType, SkipOption, Trigger};
use crate::notifier::Notifier;
use crate::utils::model::{load_db_config, save_db_config};

pub static CONFIG_DIR: LazyLock<PathBuf> = LazyLock::new(|| {
    ARGS.config_dir
        .clone()
        .or_else(|| dirs::config_dir().map(|dir| dir.join("bili-sync")))
        .expect("No config path found")
});

fn validate_trigger(trigger: &Trigger) -> Option<&'static str> {
    match trigger {
        Trigger::Interval(secs) if *secs < 60 => Some("下载任务执行间隔时间不能小于 60 秒"),
        Trigger::Cron(cron)
            if CronParser::builder()
                .seconds(croner::parser::Seconds::Required)
                .dom_and_dow(true)
                .build()
                .parse(cron)
                .is_err() =>
        {
            Some("Cron 表达式无效，正确格式为“秒 分 时 日 月 周”")
        }
        _ => None,
    }
}

#[derive(Serialize, Deserialize, Validate, Clone)]
pub struct Config {
    pub auth_token: String,
    pub bind_address: String,
    pub credential: Credential,
    #[serde(default)]
    pub submission_credential_pool: Vec<Credential>,
    pub filter_option: FilterOption,
    pub danmaku_option: DanmakuOption,
    #[serde(default)]
    pub skip_option: SkipOption,
    pub video_name: String,
    pub page_name: String,
    #[serde(default)]
    pub notifiers: Option<Arc<Vec<Notifier>>>,
    #[serde(default)]
    pub ignore_common_errors: bool,
    #[serde(default = "default_favorite_path")]
    pub favorite_default_path: String,
    #[serde(default = "default_collection_path")]
    pub collection_default_path: String,
    #[serde(default = "default_submission_path")]
    pub submission_default_path: String,
    pub interval: Trigger,
    pub upper_path: PathBuf,
    pub nfo_time_type: NFOTimeType,
    pub concurrent_limit: ConcurrentLimit,
    pub time_format: String,
    pub cdn_sorting: bool,
    #[serde(default)]
    pub try_upower_anyway: bool,
    pub version: u64,
}

impl Config {
    pub async fn load_from_database(connection: &DatabaseConnection) -> Result<Option<Result<Self>>> {
        load_db_config(connection).await
    }

    pub async fn save_to_database(&self, connection: &DatabaseConnection) -> Result<()> {
        save_db_config(self, connection).await
    }

    pub fn check(&self) -> Result<()> {
        let mut errors = Vec::new();
        if !self.upper_path.is_absolute() {
            errors.push("up 主头像保存的路径应为绝对路径".to_owned());
        }
        if self.video_name.is_empty() {
            errors.push("未设置 video_name 模板".to_owned());
        }
        if self.page_name.is_empty() {
            errors.push("未设置 page_name 模板".to_owned());
        }
        let credential = &self.credential;
        if !credential.is_complete() {
            errors.push("Credential 信息不完整，请确保填写完整".to_owned());
        }
        for (index, credential) in self.submission_credential_pool.iter().enumerate() {
            if !credential.is_complete() {
                errors.push(format!("投稿刷新账号池中的第 {} 个账号凭据不完整", index + 1));
            }
        }
        if !self
            .submission_credential_pool
            .iter()
            .map(|credential| credential.dedeuserid.as_str())
            .all_unique()
        {
            errors.push("投稿刷新账号池中存在重复账号".to_owned());
        }
        if !(self.concurrent_limit.video > 0 && self.concurrent_limit.page > 0) {
            errors.push("video 和 page 允许的并发数必须大于 0".to_owned());
        }
        if let Some(error) = validate_trigger(&self.interval) {
            errors.push(error.to_owned());
        }
        if !errors.is_empty() {
            bail!(errors.into_iter().map(|e| format!("- {}", e)).join("\n"));
        }
        Ok(())
    }
}

impl Default for Config {
    fn default() -> Self {
        Self {
            auth_token: default_auth_token(),
            bind_address: default_bind_address(),
            credential: Credential::default(),
            submission_credential_pool: Vec::new(),
            filter_option: FilterOption::default(),
            danmaku_option: DanmakuOption::default(),
            skip_option: SkipOption::default(),
            video_name: "{{title}}".to_owned(),
            page_name: "{{bvid}}".to_owned(),
            notifiers: None,
            ignore_common_errors: false,
            favorite_default_path: default_favorite_path(),
            collection_default_path: default_collection_path(),
            submission_default_path: default_submission_path(),
            interval: Trigger::default(),
            upper_path: CONFIG_DIR.join("upper_face"),
            nfo_time_type: NFOTimeType::FavTime,
            concurrent_limit: ConcurrentLimit::default(),
            time_format: default_time_format(),
            cdn_sorting: false,
            try_upower_anyway: false,
            version: 0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Config, validate_trigger};
    use crate::bilibili::Credential;
    use crate::config::Trigger;

    fn complete_credential(dedeuserid: &str) -> Credential {
        Credential {
            sessdata: "sessdata".to_owned(),
            bili_jct: "bili_jct".to_owned(),
            buvid3: "buvid3".to_owned(),
            dedeuserid: dedeuserid.to_owned(),
            ac_time_value: "ac_time_value".to_owned(),
        }
    }

    fn valid_config() -> Config {
        Config {
            auth_token: "auth_token".to_owned(),
            bind_address: "127.0.0.1:12345".to_owned(),
            credential: complete_credential("primary"),
            submission_credential_pool: Vec::new(),
            filter_option: Default::default(),
            danmaku_option: Default::default(),
            skip_option: Default::default(),
            video_name: "{{title}}".to_owned(),
            page_name: "{{bvid}}".to_owned(),
            notifiers: None,
            ignore_common_errors: false,
            favorite_default_path: "favorite".to_owned(),
            collection_default_path: "collection".to_owned(),
            submission_default_path: "submission".to_owned(),
            interval: Trigger::Interval(60),
            upper_path: r"C:\upper".into(),
            nfo_time_type: Default::default(),
            concurrent_limit: Default::default(),
            time_format: "%Y-%m-%d".to_owned(),
            cdn_sorting: false,
            try_upower_anyway: false,
            version: 0,
        }
    }

    #[test]
    fn interval_allows_sixty_seconds() {
        assert_eq!(validate_trigger(&Trigger::Interval(60)), None);
        assert_eq!(
            validate_trigger(&Trigger::Interval(59)),
            Some("下载任务执行间隔时间不能小于 60 秒")
        );
    }

    #[test]
    fn config_without_submission_credential_pool_is_backward_compatible() {
        let mut value = serde_json::to_value(valid_config()).unwrap();
        value.as_object_mut().unwrap().remove("submission_credential_pool");

        let config: Config = serde_json::from_value(value).unwrap();
        assert!(config.submission_credential_pool.is_empty());
    }

    #[test]
    fn config_rejects_duplicate_submission_credentials() {
        let mut config = valid_config();
        config.submission_credential_pool = vec![complete_credential("1"), complete_credential("1")];

        assert!(
            config
                .check()
                .unwrap_err()
                .to_string()
                .contains("投稿刷新账号池中存在重复账号")
        );
    }
}
