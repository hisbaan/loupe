use std::{collections::HashMap, sync::Arc};

use sqlx::SqlitePool;
use tokio::sync::{Mutex, OwnedMutexGuard};

use crate::{config::Config, crypto::Cipher, guides::agent, pulls::PullListCache, setup::SetupState};

#[derive(Clone)]
pub struct AppState {
    pub config: Arc<Config>,
    pub db: SqlitePool,
    pub cipher: Arc<Cipher>,
    pub http: reqwest::Client,
    /// Present while the GitHub App hasn't been configured.
    pub setup: Option<Arc<SetupState>>,
    github_refreshes: Arc<Mutex<HashMap<i64, Arc<Mutex<()>>>>>,
    pub pull_lists: Arc<PullListCache>,
    /// Guides coding agents have started over MCP and not yet submitted.
    pub agent_guides: Arc<agent::Pending>,
}

impl AppState {
    pub fn new(config: Config, db: SqlitePool) -> Self {
        let cipher = Cipher::new(&config.secret_key);
        let http = reqwest::Client::builder()
            .user_agent(concat!("loupe/", env!("CARGO_PKG_VERSION")))
            .build()
            .expect("reqwest client");
        let setup = config.github.is_none().then(|| Arc::new(SetupState::new()));
        Self {
            setup,
            config: Arc::new(config),
            db,
            cipher: Arc::new(cipher),
            http,
            github_refreshes: Arc::default(),
            pull_lists: Arc::default(),
            agent_guides: Arc::default(),
        }
    }

    pub async fn lock_github_refresh(&self, user_id: i64) -> OwnedMutexGuard<()> {
        let lock = self.github_refreshes.lock().await.entry(user_id).or_default().clone();
        lock.lock_owned().await
    }
}
