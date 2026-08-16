use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use anyhow::{Result, bail};
use leaky_bucket::RateLimiter;
use parking_lot::Once;
use reqwest::{Method, header};
use ua_generator::ua;

use crate::bilibili::Credential;
use crate::bilibili::credential::WbiImg;
use crate::config::{RateLimit, VersionedCache};

// 一个对 reqwest::Client 的简单封装，用于 Bilibili 请求
#[derive(Clone)]
pub struct Client(reqwest::Client);

impl Client {
    pub fn new() -> Self {
        static INIT: Once = Once::new();
        INIT.call_once(|| {
            rustls::crypto::ring::default_provider()
                .install_default()
                .expect("Failed to install rustls crypto provider");
        });
        // 正常访问 api 所必须的 header，作为默认 header 添加到每个请求中
        let mut headers = header::HeaderMap::new();
        headers.insert(
            header::USER_AGENT,
            header::HeaderValue::from_static(ua::spoof_chrome_ua()),
        );
        headers.insert(
            header::REFERER,
            header::HeaderValue::from_static("https://www.bilibili.com/"),
        );
        Self(
            reqwest::Client::builder()
                .default_headers(headers)
                .gzip(true)
                .connect_timeout(std::time::Duration::from_secs(10))
                .read_timeout(std::time::Duration::from_secs(10))
                .build()
                .expect("failed to build reqwest client"),
        )
    }

    // a wrapper of reqwest::Client::request to add credential to the request
    pub fn request(&self, method: Method, url: &str, credential: Option<&Credential>) -> reqwest::RequestBuilder {
        let mut req = self.0.request(method, url);
        // 如果有 credential，会将其转换成 cookie 添加到请求的 header 中
        if let Some(credential) = credential {
            req = req.header(
                header::COOKIE,
                format!(
                    "buvid3={}; SESSDATA={}; bili_jct={}; DedeUserID={}",
                    credential.buvid3, credential.sessdata, credential.bili_jct, credential.dedeuserid
                ),
            );
        }
        req
    }
}

// clippy 建议实现 Default trait
impl Default for Client {
    fn default() -> Self {
        Self::new()
    }
}

enum Limiter {
    Latest(VersionedCache<Option<RateLimiter>>),
    Snapshot(Arc<Option<RateLimiter>>),
}

pub struct BiliClient {
    pub client: Client,
    limiter: Limiter,
    submission_credential_cursor: Arc<AtomicUsize>,
}

impl BiliClient {
    pub fn new() -> Self {
        let client = Client::new();
        let limiter = Limiter::Latest(
            VersionedCache::new(|config| {
                Ok(config
                    .concurrent_limit
                    .rate_limit
                    .as_ref()
                    .map(|RateLimit { limit, duration }| {
                        RateLimiter::builder()
                            .initial(*limit)
                            .refill(*limit)
                            .max(*limit)
                            .interval(Duration::from_millis(*duration))
                            .build()
                    }))
            })
            .expect("failed to create rate limiter"),
        );
        Self {
            client,
            limiter,
            submission_credential_cursor: Arc::new(AtomicUsize::new(0)),
        }
    }

    /// 获取当前 BiliClient 的快照，快照中的限流器固定不变
    pub fn snapshot(&self) -> Result<Self> {
        let Limiter::Latest(inner) = &self.limiter else {
            // 语法上没问题，但语义上不允许对快照进行快照
            bail!("cannot snapshot a snapshot BiliClient");
        };
        Ok(Self {
            client: self.client.clone(),
            limiter: Limiter::Snapshot(inner.snapshot()),
            submission_credential_cursor: self.submission_credential_cursor.clone(),
        })
    }

    /// 获取一个预构建的请求，通过该方法获取请求时会检查并等待速率限制
    pub async fn request(&self, method: Method, url: &str, credential: &Credential) -> reqwest::RequestBuilder {
        match &self.limiter {
            Limiter::Latest(inner) => {
                if let Some(limiter) = inner.read().as_ref() {
                    limiter.acquire_one().await;
                }
            }
            Limiter::Snapshot(inner) => {
                if let Some(limiter) = inner.as_ref() {
                    limiter.acquire_one().await;
                }
            }
        }
        self.client.request(method, url, Some(credential))
    }

    /// 检查并刷新 Credential，不需要刷新返回 Ok(None)，需要刷新返回 Ok(Some(new_credential))
    pub async fn check_refresh(&self, credential: &Credential) -> Result<Option<Credential>> {
        if !credential.need_refresh(&self.client).await? {
            return Ok(None);
        }
        Ok(Some(credential.refresh(&self.client).await?))
    }

    /// 获取 wbi img，用于生成请求签名
    pub async fn wbi_img(&self, credential: &Credential) -> Result<WbiImg> {
        credential.wbi_img(&self.client).await
    }

    /// 为投稿扫描选择凭据。账号池为空时返回 None，否则按调用顺序轮换账号池。
    pub fn next_submission_credential<'a>(&self, pool: &'a [Credential]) -> Option<&'a Credential> {
        if pool.is_empty() {
            return None;
        }
        let index = self.submission_credential_cursor.fetch_add(1, Ordering::Relaxed) % pool.len();
        Some(&pool[index])
    }

    pub fn inner_client(&self) -> &reqwest::Client {
        &self.client.0
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::AtomicUsize;

    use super::{BiliClient, Client, Limiter};
    use crate::bilibili::Credential;

    #[test]
    fn submission_credential_pool_rotates_without_primary_fallback() {
        let client = BiliClient {
            client: Client::new(),
            limiter: Limiter::Snapshot(Arc::new(None)),
            submission_credential_cursor: Arc::new(AtomicUsize::new(0)),
        };
        let pool = vec![
            Credential {
                dedeuserid: "pool-1".to_owned(),
                ..Default::default()
            },
            Credential {
                dedeuserid: "pool-2".to_owned(),
                ..Default::default()
            },
        ];

        assert!(client.next_submission_credential(&[]).is_none());
        assert_eq!(client.next_submission_credential(&pool).unwrap().dedeuserid, "pool-1");
        assert_eq!(client.next_submission_credential(&pool).unwrap().dedeuserid, "pool-2");
        assert_eq!(client.next_submission_credential(&pool).unwrap().dedeuserid, "pool-1");
    }
}
