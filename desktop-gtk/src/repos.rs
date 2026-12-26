//! Native Rust fetcher for Mihon/Tachiyomi extension repositories.
//!
//! Supports the legacy `index.min.json` / `repo.json` formats and the newer
//! extension-store index (`index.pb`, gzip-compressed protobuf, or its JSON form).

use crate::model::{ExtensionRepo, RepoExtensionEntry, RepoSourceEntry};
use crate::store::now_ms;
use anyhow::{Context, Result, bail};
use prost::Message;
use serde::Deserialize;
use std::io::Read;
use std::time::Duration;

/// Cap on a downloaded index body.
const MAX_BODY_BYTES: u64 = 32 * 1024 * 1024;
/// Cap on a decompressed index body (guards against gzip bombs).
const MAX_DECOMPRESSED_BYTES: u64 = 256 * 1024 * 1024;
/// Maximum number of `indexV2` redirections followed.
const MAX_INDEX_HOPS: u8 = 3;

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

/// Extension-store protobuf schema (mirrors Mihon's `NetworkExtensionStore`).
/// The same structs are used for the JSON form of the store.
#[derive(Clone, PartialEq, Message, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Store {
    #[prost(string, tag = "1")]
    name: String,
    #[prost(string, tag = "2")]
    badge_label: String,
    #[prost(string, tag = "3")]
    signing_key: String,
    #[prost(message, optional, tag = "4")]
    contact: Option<Contact>,
    #[prost(string, tag = "5")]
    icon: String,
    #[prost(message, optional, tag = "101")]
    extension_list: Option<ExtensionList>,
    #[prost(string, optional, tag = "102")]
    extension_list_url: Option<String>,
}

#[derive(Clone, PartialEq, Message, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Contact {
    #[prost(string, tag = "1")]
    website: String,
    #[prost(string, optional, tag = "2")]
    discord: Option<String>,
}

#[derive(Clone, PartialEq, Message, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct ExtensionList {
    #[prost(message, repeated, tag = "1")]
    extensions: Vec<StoreExtension>,
}

#[derive(Clone, PartialEq, Message, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct StoreExtension {
    #[prost(string, tag = "1")]
    name: String,
    #[prost(string, tag = "2")]
    package_name: String,
    #[prost(message, optional, tag = "3")]
    resources: Option<Resources>,
    #[prost(string, tag = "4")]
    extension_lib: String,
    #[prost(int64, tag = "5")]
    version_code: i64,
    #[prost(string, tag = "6")]
    version_name: String,
    /// 0 unspecified, 1 safe, 2 mixed, 3 nsfw.
    #[prost(int32, tag = "7")]
    #[serde(deserialize_with = "content_warning_from_json")]
    content_warning: i32,
    #[prost(message, repeated, tag = "8")]
    sources: Vec<StoreSource>,
}

#[derive(Clone, PartialEq, Message, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Resources {
    #[prost(string, tag = "1")]
    apk_url: String,
    #[prost(string, tag = "2")]
    icon_url: String,
    #[prost(string, optional, tag = "501")]
    jar_url: Option<String>,
}

#[derive(Clone, PartialEq, Message, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct StoreSource {
    #[prost(int64, tag = "1")]
    id: i64,
    #[prost(string, tag = "2")]
    name: String,
    #[prost(string, tag = "3")]
    language: String,
    #[prost(string, tag = "4")]
    home_url: String,
    #[prost(string, repeated, tag = "5")]
    mirror_urls: Vec<String>,
    #[prost(string, optional, tag = "7")]
    message: Option<String>,
}

/// JSON stores may spell the content warning as a number or as an enum name.
fn content_warning_from_json<'de, D>(d: D) -> std::result::Result<i32, D::Error>
where
    D: serde::Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Raw {
        Num(i32),
        Name(String),
    }
    Ok(match Raw::deserialize(d)? {
        Raw::Num(n) => n,
        Raw::Name(s) => match s.to_ascii_uppercase().as_str() {
            "SAFE" | "CONTENT_WARNING_SAFE" => 1,
            "MIXED" | "CONTENT_WARNING_MIXED" => 2,
            "NSFW" | "CONTENT_WARNING_NSFW" => 3,
            _ => 0,
        },
    })
}

/// Repository metadata and entries parsed from an index, before the owning
/// repo's base URL and name are applied.
#[derive(Debug, Default)]
struct ParsedIndex {
    name: Option<String>,
    website: Option<String>,
    signing_key_fingerprint: Option<String>,
    entries: Vec<RepoExtensionEntry>,
}

type Fetcher<'a> = &'a dyn Fn(&str) -> Result<Vec<u8>>;

/// Normalizes a user-entered repo URL into `(base_url, index_url)`.
///
/// Accepts a directory URL (e.g. `https://example.org/repo`, which gets
/// `/index.min.json` appended), a legacy `index.min.json` / `index.json` /
/// `repo.json` URL, or the URL of any other index file such as `index.pb`
/// (used as is, with its parent directory as base).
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
    if let Some(base) = trimmed.strip_suffix("/repo.json") {
        return Ok((base.to_owned(), format!("{base}/index.min.json")));
    }
    if let Some((scheme, rest)) = trimmed.split_once("://")
        && let Some((parent, last)) = rest.rsplit_once('/')
        && last.contains('.')
    {
        return Ok((format!("{scheme}://{parent}"), trimmed.to_owned()));
    }
    Ok((trimmed.to_owned(), format!("{trimmed}/index.min.json")))
}

/// Downloads a URL into memory, capped at [`MAX_BODY_BYTES`].
fn http_get(agent: &ureq::Agent, url: &str) -> Result<Vec<u8>> {
    let resp = agent
        .get(url)
        .call()
        .with_context(|| format!("fetching {url}"))?;
    let mut buf = Vec::new();
    resp.into_reader()
        .take(MAX_BODY_BYTES + 1)
        .read_to_end(&mut buf)
        .with_context(|| format!("reading response from {url}"))?;
    if buf.len() as u64 > MAX_BODY_BYTES {
        bail!("response from {url} exceeds {MAX_BODY_BYTES} bytes");
    }
    Ok(buf)
}

/// Decompresses `bytes` when they start with the gzip magic, else returns them.
fn gunzip_if_needed(bytes: Vec<u8>) -> Result<Vec<u8>> {
    if bytes.starts_with(&[0x1f, 0x8b]) {
        let mut out = Vec::new();
        flate2::read::GzDecoder::new(bytes.as_slice())
            .take(MAX_DECOMPRESSED_BYTES + 1)
            .read_to_end(&mut out)
            .context("decompressing gzip body")?;
        if out.len() as u64 > MAX_DECOMPRESSED_BYTES {
            bail!("decompressed body exceeds {MAX_DECOMPRESSED_BYTES} bytes");
        }
        Ok(out)
    } else {
        Ok(bytes)
    }
}

fn first_byte(bytes: &[u8]) -> Option<u8> {
    bytes.iter().copied().find(|b| !b.is_ascii_whitespace())
}

/// Resolves a possibly relative URL against the repo base.
fn resolve_url(base_url: &str, url: &str) -> String {
    if url.starts_with("http://") || url.starts_with("https://") {
        url.to_owned()
    } else {
        format!(
            "{}/{}",
            base_url.trim_end_matches('/'),
            url.trim_start_matches('/')
        )
    }
}

fn parse_legacy_meta(fetch: Fetcher<'_>, base_url: &str) -> Option<RepoMetaInner> {
    let bytes = fetch(&format!("{base_url}/repo.json")).ok()?;
    parse_repo_json_meta(&gunzip_if_needed(bytes).ok()?)
}

fn parse_repo_json_meta(bytes: &[u8]) -> Option<RepoMetaInner> {
    serde_json::from_slice::<RepoMeta>(bytes).ok()?.meta
}

/// Loads and parses an index, dispatching on its format like the Android app.
fn load_index(
    fetch: Fetcher<'_>,
    base_url: &str,
    index_url: &str,
    hops: u8,
) -> Result<ParsedIndex> {
    let body = gunzip_if_needed(fetch(index_url)?)?;
    match first_byte(&body) {
        Some(b'[') => {
            let entries: Vec<RepoExtensionEntry> =
                serde_json::from_slice(&body).with_context(|| format!("parsing {index_url}"))?;
            let meta = parse_legacy_meta(fetch, base_url);
            Ok(ParsedIndex {
                name: meta.as_ref().and_then(|m| m.name.clone()),
                website: meta.as_ref().and_then(|m| m.website.clone()),
                signing_key_fingerprint: meta.and_then(|m| m.signing_key_fingerprint),
                entries,
            })
        }
        Some(b'{') => {
            let value: serde_json::Value =
                serde_json::from_slice(&body).with_context(|| format!("parsing {index_url}"))?;
            if value.get("meta").is_some() {
                // Legacy repo.json: follow `indexV2` when present, else use index.min.json.
                let v2 = value
                    .pointer("/meta/indexV2")
                    .and_then(serde_json::Value::as_str)
                    .filter(|s| !s.is_empty());
                let next = v2.map_or_else(
                    || format!("{base_url}/index.min.json"),
                    |u| resolve_url(base_url, u),
                );
                if hops >= MAX_INDEX_HOPS || next == index_url {
                    bail!("{index_url} does not point to a usable index");
                }
                let mut parsed = load_index(fetch, base_url, &next, hops + 1)?;
                if let Some(meta) = parse_repo_json_meta(&body) {
                    parsed.name = parsed.name.or(meta.name);
                    parsed.website = parsed.website.or(meta.website);
                    parsed.signing_key_fingerprint = parsed
                        .signing_key_fingerprint
                        .or(meta.signing_key_fingerprint);
                }
                Ok(parsed)
            } else {
                let store: Store = serde_json::from_value(value)
                    .with_context(|| format!("parsing store {index_url}"))?;
                finish_store(fetch, base_url, store)
            }
        }
        Some(_) => {
            let store = Store::decode(body.as_slice())
                .with_context(|| format!("decoding protobuf store {index_url}"))?;
            finish_store(fetch, base_url, store)
        }
        None => bail!("{index_url} returned an empty body"),
    }
}

/// Resolves a store's extension list (fetching `extensionListUrl` if needed)
/// and maps it to entries.
fn finish_store(fetch: Fetcher<'_>, base_url: &str, store: Store) -> Result<ParsedIndex> {
    let list = match (&store.extension_list, store.extension_list_url.as_deref()) {
        (Some(list), _) => list.clone(),
        (None, Some(url)) if !url.is_empty() => {
            let url = resolve_url(base_url, url);
            let body = gunzip_if_needed(fetch(&url)?)?;
            if first_byte(&body) == Some(b'{') {
                serde_json::from_slice(&body)
                    .with_context(|| format!("parsing extension list {url}"))?
            } else {
                ExtensionList::decode(body.as_slice())
                    .with_context(|| format!("decoding extension list {url}"))?
            }
        }
        _ => ExtensionList::default(),
    };
    let non_empty = |s: &str| (!s.trim().is_empty()).then(|| s.to_owned());
    Ok(ParsedIndex {
        name: non_empty(&store.name),
        website: store.contact.as_ref().and_then(|c| non_empty(&c.website)),
        signing_key_fingerprint: non_empty(&store.signing_key),
        entries: list.extensions.iter().map(entry_from_store).collect(),
    })
}

fn entry_from_store(ext: &StoreExtension) -> RepoExtensionEntry {
    let mut langs: Vec<&str> = ext
        .sources
        .iter()
        .map(|s| s.language.as_str())
        .filter(|l| !l.is_empty())
        .collect();
    langs.sort_unstable();
    langs.dedup();
    let lang = match langs.as_slice() {
        [single] => (*single).to_owned(),
        _ => "all".to_owned(),
    };
    let resources = ext.resources.clone().unwrap_or_default();
    RepoExtensionEntry {
        name: ext.name.clone(),
        pkg: ext.package_name.clone(),
        apk: resources.apk_url,
        lang,
        code: ext.version_code,
        version: ext.version_name.clone(),
        nsfw: i32::from(ext.content_warning >= 2),
        sources: ext
            .sources
            .iter()
            .map(|s| RepoSourceEntry {
                name: s.name.clone(),
                lang: s.language.clone(),
                id: s.id.to_string(),
                base_url: s.home_url.clone(),
            })
            .collect(),
        repo_base_url: String::new(),
        repo_name: String::new(),
        icon_url: Some(resources.icon_url).filter(|u| !u.is_empty()),
        jar_url: resources.jar_url.filter(|u| !u.is_empty()),
    }
}

/// Fetches a Mihon-compatible extension repository index (legacy JSON or
/// extension-store protobuf) and its metadata.
///
/// # Errors
/// Returns an error on network failure, non-2xx HTTP status, or an
/// undecodable index.
pub fn fetch_repo(raw_url: &str) -> Result<(ExtensionRepo, Vec<RepoExtensionEntry>)> {
    let (base_url, index_url) = normalize_repo_url(raw_url)?;
    let agent = ureq::AgentBuilder::new()
        .timeout(Duration::from_secs(30))
        .user_agent("KomaKit-Desktop/0.1")
        .build();
    let fetch = |url: &str| http_get(&agent, url);
    build_repo(&fetch, base_url, index_url)
}

fn build_repo(
    fetch: Fetcher<'_>,
    base_url: String,
    index_url: String,
) -> Result<(ExtensionRepo, Vec<RepoExtensionEntry>)> {
    let ParsedIndex {
        name,
        website,
        signing_key_fingerprint,
        mut entries,
    } = load_index(fetch, &base_url, &index_url, 0)?;

    let fallback_name = base_url
        .split('/')
        .rev()
        .find(|s| !s.is_empty())
        .unwrap_or(&base_url)
        .to_owned();
    let name = name
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(fallback_name);

    for entry in &mut entries {
        entry.repo_base_url.clone_from(&base_url);
        entry.repo_name.clone_from(&name);
    }

    let repo = ExtensionRepo {
        name,
        base_url,
        index_url,
        website,
        signing_key_fingerprint,
        last_refreshed_ms: now_ms(),
    };
    Ok((repo, entries))
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::{Compression, write::GzEncoder};
    use std::io::Write;

    fn gzip(bytes: &[u8]) -> Vec<u8> {
        let mut enc = GzEncoder::new(Vec::new(), Compression::fast());
        enc.write_all(bytes).unwrap();
        enc.finish().unwrap()
    }

    fn sample_store() -> Store {
        let ext = |name: &str, pkg: &str, langs: &[&str], warn: i32| StoreExtension {
            name: name.into(),
            package_name: pkg.into(),
            resources: Some(Resources {
                apk_url: format!("https://cdn.example.org/{pkg}.apk"),
                icon_url: format!("https://cdn.example.org/{pkg}.png"),
                jar_url: None,
            }),
            extension_lib: "1.6".into(),
            version_code: 7,
            version_name: "1.6.7".into(),
            content_warning: warn,
            sources: langs
                .iter()
                .enumerate()
                .map(|(i, l)| StoreSource {
                    id: 100 + i as i64,
                    name: name.into(),
                    language: (*l).into(),
                    home_url: "https://example.org".into(),
                    ..StoreSource::default()
                })
                .collect(),
        };
        Store {
            name: "Test Store".into(),
            signing_key: "abcd".into(),
            contact: Some(Contact {
                website: "https://example.org".into(),
                discord: None,
            }),
            extension_list: Some(ExtensionList {
                extensions: vec![
                    ext("Tachiyomi: One", "pkg.one", &["en"], 1),
                    ext("Multi", "pkg.multi", &["en", "fr"], 3),
                ],
            }),
            ..Store::default()
        }
    }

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

    #[test]
    fn normalizes_extended_repo_urls() {
        let (b, i) = normalize_repo_url("https://example.org/x/repo.json").unwrap();
        assert_eq!(b, "https://example.org/x");
        assert_eq!(i, "https://example.org/x/index.min.json");

        let (b, i) =
            normalize_repo_url("https://github.com/keiyoushi/extensions/raw/repo/index.pb")
                .unwrap();
        assert_eq!(b, "https://github.com/keiyoushi/extensions/raw/repo");
        assert_eq!(
            i,
            "https://github.com/keiyoushi/extensions/raw/repo/index.pb"
        );

        let (b, i) = normalize_repo_url("https://example.org/a/store.bin").unwrap();
        assert_eq!(b, "https://example.org/a");
        assert_eq!(i, "https://example.org/a/store.bin");

        let (b, i) = normalize_repo_url("https://example.org").unwrap();
        assert_eq!(b, "https://example.org");
        assert_eq!(i, "https://example.org/index.min.json");
    }

    #[test]
    fn parses_gzipped_protobuf_store() {
        let body = gzip(&sample_store().encode_to_vec());
        let fetch = |_: &str| Ok(body.clone());
        let (repo, entries) = build_repo(
            &fetch,
            "https://example.org/r".into(),
            "https://example.org/r/index.pb".into(),
        )
        .unwrap();
        assert_eq!(repo.name, "Test Store");
        assert_eq!(repo.website.as_deref(), Some("https://example.org"));
        assert_eq!(repo.signing_key_fingerprint.as_deref(), Some("abcd"));
        assert_eq!(repo.index_url, "https://example.org/r/index.pb");
        assert_eq!(entries.len(), 2);
        let one = &entries[0];
        assert_eq!(one.lang, "en");
        assert_eq!(one.nsfw, 0);
        assert_eq!(one.code, 7);
        assert_eq!(one.apk, "https://cdn.example.org/pkg.one.apk");
        assert_eq!(one.apk_download_url(), one.apk);
        assert_eq!(
            one.icon_url.as_deref(),
            Some("https://cdn.example.org/pkg.one.png")
        );
        assert_eq!(one.sources.len(), 1);
        assert_eq!(one.repo_name, "Test Store");
        assert_eq!(entries[1].lang, "all");
        assert_eq!(entries[1].nsfw, 1);
    }

    #[test]
    fn follows_extension_list_url() {
        let mut store = sample_store();
        let list = store.extension_list.take().unwrap();
        store.extension_list_url = Some("list.pb".into());
        let store_body = store.encode_to_vec();
        let list_body = gzip(&list.encode_to_vec());
        let fetch = |url: &str| {
            if url == "https://example.org/r/list.pb" {
                Ok(list_body.clone())
            } else {
                Ok(store_body.clone())
            }
        };
        let (_, entries) = build_repo(
            &fetch,
            "https://example.org/r".into(),
            "https://example.org/r/index.pb".into(),
        )
        .unwrap();
        assert_eq!(entries.len(), 2);
    }

    #[test]
    fn parses_legacy_index_with_meta() {
        let index =
            br#"[{"name":"A","pkg":"p.a","apk":"a.apk","lang":"en","code":1,"version":"1.0"}]"#;
        let meta = br#"{"meta":{"name":"Legacy","website":"https://w.example"}}"#;
        let fetch = |url: &str| {
            if url.ends_with("/repo.json") {
                Ok(meta.to_vec())
            } else {
                Ok(index.to_vec())
            }
        };
        let (repo, entries) = build_repo(
            &fetch,
            "https://example.org/r".into(),
            "https://example.org/r/index.min.json".into(),
        )
        .unwrap();
        assert_eq!(repo.name, "Legacy");
        assert_eq!(
            entries[0].apk_download_url(),
            "https://example.org/r/apk/a.apk"
        );
    }

    /// Manual check against a downloaded keiyoushi index.
    #[test]
    #[ignore = "needs a local sample file"]
    fn manual_parse_sample_file() {
        let path = std::env::var("KOMAKIT_SAMPLE_PB").unwrap();
        let body = std::fs::read(path).unwrap();
        let fetch = |_: &str| Ok(body.clone());
        let (repo, entries) =
            build_repo(&fetch, "https://x/r".into(), "https://x/r/index.pb".into()).unwrap();
        println!("repo: {repo:?}");
        println!("count: {}", entries.len());
        let flame = entries
            .iter()
            .find(|e| e.pkg == "eu.kanade.tachiyomi.extension.en.flamecomics");
        println!("flame: {flame:?}");
        assert!(flame.is_some());
    }

    /// Manual check: real network fetch.
    #[test]
    #[ignore = "network"]
    fn manual_fetch_keiyoushi() {
        let (repo, entries) =
            fetch_repo("https://github.com/keiyoushi/extensions/raw/repo/index.pb").unwrap();
        println!("repo: {repo:?}");
        println!("count: {}", entries.len());
        assert!(!entries.is_empty());
    }
}
