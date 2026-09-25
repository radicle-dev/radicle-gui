pub mod client;
pub mod cob;
pub mod inventory;
pub mod node;
pub mod policy;
pub mod release;
pub mod repo;

use anyhow::{Context, Result};
use meilisearch_sdk::client::Client;

use crate::config::Config;

/// Version stamped into every document as `"v"`. httpd refuses documents
/// with a different version, which makes indexer/httpd deploys safe to
/// order: deploy radicle-search first, let the rescan rewrite documents.
/// Bump it when a field is removed or renamed, changes type or meaning, or
/// when the indexer starts deriving an existing field differently. Adding a
/// field with a serde default does not bump it.
pub const SCHEMA_VERSION: u32 = 1;

/// Meilisearch's search route silently truncates results beyond
/// `pagination.maxTotalHits` (default 1000). Text search reads through that
/// route, so the repo, cob and release indexes raise the cap to this value,
/// and the read client refuses a search that reaches past it. Listings read
/// through the documents route, which has no cap.
pub const MAX_TOTAL_HITS: usize = 10_000;

/// Handles to the seven Meilisearch indexes owned by radicle-search.
pub struct Indexes {
    pub repos: client::Index,
    pub issues: client::Index,
    pub patches: client::Index,
    pub releases: client::Index,
    pub nodes: client::Index,
    pub policies: client::Index,
    pub inventory: client::Index,
}

impl Indexes {
    pub fn connect(config: &Config) -> Result<Self> {
        let client = Client::new(&config.meili_url, config.meili_key.as_deref())
            .context("failed to construct Meilisearch client")?;
        let wait = client::TaskWait {
            interval: config.task_poll_interval,
            timeout: config.task_timeout,
        };
        Ok(Self {
            repos: client::Index::new(&client, &config.index_name("repos"), wait),
            issues: client::Index::new(&client, &config.index_name("issues"), wait),
            patches: client::Index::new(&client, &config.index_name("patches"), wait),
            releases: client::Index::new(&client, &config.index_name("releases"), wait),
            nodes: client::Index::new(&client, &config.index_name("nodes"), wait),
            policies: client::Index::new(&client, &config.index_name("policies"), wait),
            inventory: client::Index::new(&client, &config.index_name("inventory"), wait),
        })
    }

    pub async fn configure_all_with_retry(&self) -> Result<()> {
        self.repos.configure_with_retry(&repo::settings()).await?;
        self.issues.configure_with_retry(&cob::settings()).await?;
        self.patches.configure_with_retry(&cob::settings()).await?;
        self.releases
            .configure_with_retry(&release::settings())
            .await?;
        self.nodes.configure_with_retry(&node::settings()).await?;
        self.policies
            .configure_with_retry(&policy::settings())
            .await?;
        self.inventory
            .configure_with_retry(&inventory::settings())
            .await?;
        Ok(())
    }
}
