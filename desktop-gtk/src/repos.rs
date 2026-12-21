//! Native Rust fetcher for Mihon/Tachiyomi extension repositories (`index.min.json`).

use crate::model::{ExtensionRepo, RepoExtensionEntry};
use crate::store::now_ms;
use anyhow::{Context, Result, bail};
use serde::Deserialize;
use std::time::Duration;

#[derive(Debug, Deserialize)]
struct RepoMeta {
    #[serde(default)]
    meta: Option<RepoMetaInner>,
}

#[derive(Debug, Deserialize)]
struct RepoMetaInner {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    website: Option<String>,
    #[serde(default)]
    signing_key_fingerprint: Option<String>,
}

/// Normalizes a user-entered repo URL into `(base_url, index_url)`.
///
/// Accepts either a directory URL (e.g. `https://example.com/repo`) or a full
/// `index.min.json` / `index.json` URL.
///
/// # Errors
/// Returns an error if the URL is empty or does not use http/https.
pub fn normalize_repo_url(raw: &str) -> Result<(String, String)> {
    let trimmed = raw.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        bail!("repository URL cannot be empty");
    }
    if !trimmed.starts_with("http://") && !trimmed.starts_with("https://") {
        bail!("repository URL must start with http:// or https://");
    }
    if let Some(base) = trimmed.strip_suffix("/index.min.json") {
        return Ok((base.to_owned(), trimmed.to_owned()));
    }
    if let Some(base) = trimmed.strip_suffix("/index.json") {
        return Ok((base.to_owned(), trimmed.to_owned()));
    }
    Ok((trimmed.to_owned(), format!("{trimmed}/index.min.json")))
}

/// Fetches a Mihon-compatible extension repository index and optional `repo.json` metadata.
///
/// # Errors
/// Returns an error on network failure, non-2xx HTTP status, or invalid JSON.
pub fn fetch_repo(raw_url: &str) -> Result<(ExtensionRepo, Vec<RepoExtensionEntry>)> {
    let (base_url, index_url) = normalize_repo_url(raw_url)?;
    let agent = ureq::AgentBuilder::new()
        .timeout(Duration::from_secs(20))
        .user_agent("KomaKit-Desktop/0.1")
        .build();

    let body = agent
        .get(&index_url)
        .call()
        .with_context(|| format!("fetching {index_url}"))?
        .into_string()
        .with_context(|| format!("reading response from {index_url}"))?;

    let mut entries: Vec<RepoExtensionEntry> =
        serde_json::from_str(&body).with_context(|| format!("parsing {index_url}"))?;

    let repo_json_url = format!("{base_url}/repo.json");
    let meta = agent
        .get(&repo_json_url)
        .call()
        .ok()
        .and_then(|r| r.into_string().ok())
        .and_then(|s| serde_json::from_str::<RepoMeta>(&s).ok())
        .and_then(|m| m.meta);

    let fallback_name = base_url
        .split('/')
        .rev()
        .find(|s| !s.is_empty())
        .unwrap_or(&base_url)
        .to_owned();

    let name = meta
        .as_ref()
        .and_then(|m| m.name.clone())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(fallback_name);

    for entry in &mut entries {
        entry.repo_base_url = base_url.clone();
        entry.repo_name = name.clone();
    }

    let repo = ExtensionRepo {
        name,
        base_url,
        index_url,
        website: meta.as_ref().and_then(|m| m.website.clone()),
        signing_key_fingerprint: meta
            .as_ref()
            .and_then(|m| m.signing_key_fingerprint.clone()),
        last_refreshed_ms: now_ms(),
    };
    Ok((repo, entries))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_repo_urls() {
        let (b, i) = normalize_repo_url("https://example.org/extensions/").unwrap();
        assert_eq!(b, "https://example.org/extensions");
        assert_eq!(i, "https://example.org/extensions/index.min.json");

        let (b2, i2) = normalize_repo_url("https://example.org/extensions/index.min.json").unwrap();
        assert_eq!(b2, "https://example.org/extensions");
        assert_eq!(i2, "https://example.org/extensions/index.min.json");

        assert!(normalize_repo_url("ftp://example.org/repo").is_err());
    }
}
