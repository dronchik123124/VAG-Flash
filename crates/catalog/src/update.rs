//! Downloads signed catalog updates.

use std::time::Duration;

use crate::bundle::{Catalog, CatalogVersion};
use crate::store::{self, CATALOG_FILE, LoadError, SIGNATURE_FILE};

/// Each format has its own release, so publishing a new one never takes the
/// updates away from an older app. Change it together with `FORMAT`.
pub const DEFAULT_BASE_URL: &str =
    "https://github.com/dronchik123124/VAG-Flash/releases/download/catalog-3/";

// The bundle is a few hundred kilobytes; anything far larger is not ours.
const MAX_BYTES: usize = 32 * 1024 * 1024;

#[derive(Debug, thiserror::Error)]
pub enum UpdateError {
    #[error("network error: {0}")]
    Network(#[from] reqwest::Error),
    #[error("{url} answered with HTTP {status}")]
    Status { url: String, status: u16 },
    #[error("{0} is larger than any catalog")]
    TooLarge(String),
    #[error("rejected: {0}")]
    Rejected(#[from] LoadError),
}

/// A verified catalog that is newer than the current one.
#[derive(Debug)]
pub struct Update {
    pub catalog: Catalog,
    pub bytes: Vec<u8>,
    pub signature: String,
}

pub fn client() -> Result<reqwest::Client, reqwest::Error> {
    reqwest::Client::builder()
        .user_agent(concat!("VAG-Flash/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(15))
        .timeout(Duration::from_secs(120))
        .build()
}

fn join(base: &str, file: &str) -> String {
    if base.ends_with('/') {
        format!("{base}{file}")
    } else {
        format!("{base}/{file}")
    }
}

async fn get(client: &reqwest::Client, url: &str) -> Result<Vec<u8>, UpdateError> {
    let response = client.get(url).send().await?;
    let status = response.status();
    if !status.is_success() {
        return Err(UpdateError::Status {
            url: url.to_owned(),
            status: status.as_u16(),
        });
    }
    if response
        .content_length()
        .is_some_and(|len| len > MAX_BYTES as u64)
    {
        return Err(UpdateError::TooLarge(url.to_owned()));
    }
    let bytes = response.bytes().await?;
    if bytes.len() > MAX_BYTES {
        return Err(UpdateError::TooLarge(url.to_owned()));
    }
    Ok(bytes.to_vec())
}

/// Fetches `catalog.json` and its signature from `base_url`. Returns `None`
/// when the remote catalog is not newer than `current`.
pub async fn check(
    client: &reqwest::Client,
    base_url: &str,
    public_key: &str,
    current: &CatalogVersion,
) -> Result<Option<Update>, UpdateError> {
    let signature = get(client, &join(base_url, SIGNATURE_FILE)).await?;
    // Invalid UTF-8 cannot be a valid signature; verification below rejects it.
    let signature = String::from_utf8_lossy(&signature).into_owned();
    let bytes = get(client, &join(base_url, CATALOG_FILE)).await?;
    let catalog = store::verify_bundle(&bytes, Some(&signature), Some(public_key), false)?;
    if catalog.version <= *current {
        return Ok(None);
    }
    Ok(Some(Update {
        catalog,
        bytes,
        signature,
    }))
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::sync::Arc;

    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    use super::*;
    use crate::bundle::Content;
    use crate::signature::tests::TestKey;
    use crate::store::{Store, newest};

    /// Minimal HTTP/1.1 server: serves fixed paths, 404 for anything else.
    async fn serve(files: HashMap<String, Vec<u8>>) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let files = Arc::new(files);
        tokio::spawn(async move {
            loop {
                let Ok((mut socket, _)) = listener.accept().await else {
                    return;
                };
                let files = files.clone();
                tokio::spawn(async move {
                    let mut buf = vec![0u8; 4096];
                    let n = socket.read(&mut buf).await.unwrap_or(0);
                    let request = String::from_utf8_lossy(&buf[..n]);
                    let path = request.split_whitespace().nth(1).unwrap_or("/").to_owned();
                    let response = match files.get(&path) {
                        Some(body) => {
                            let mut r = format!(
                                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                                body.len()
                            )
                            .into_bytes();
                            r.extend_from_slice(body);
                            r
                        }
                        None => b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec(),
                    };
                    let _ = socket.write_all(&response).await;
                    let _ = socket.shutdown().await;
                });
            }
        });
        format!("http://{addr}/catalog/")
    }

    #[test]
    fn the_address_names_the_format() {
        assert!(DEFAULT_BASE_URL.ends_with(&format!("/catalog-{}/", crate::bundle::FORMAT)));
    }

    fn version(s: &str) -> CatalogVersion {
        CatalogVersion::parse(s).unwrap()
    }

    fn published(key: &TestKey, v: &str) -> (Vec<u8>, String) {
        let bytes = Catalog::new(version(v), Content::default())
            .to_json()
            .unwrap();
        let sig = key.sign(&bytes);
        (bytes, sig)
    }

    fn files(bytes: Vec<u8>, sig: String) -> HashMap<String, Vec<u8>> {
        HashMap::from([
            ("/catalog/catalog.json".to_owned(), bytes),
            ("/catalog/catalog.json.minisig".to_owned(), sig.into_bytes()),
        ])
    }

    #[tokio::test]
    async fn valid_update_is_accepted_and_stored() {
        let key = TestKey::generate();
        let (bytes, sig) = published(&key, "2026-12-01.1");
        let base = serve(files(bytes, sig)).await;
        let update = check(
            &client().unwrap(),
            &base,
            &key.public,
            &version("2026-11-30.1"),
        )
        .await
        .unwrap()
        .expect("newer catalog");
        assert_eq!(update.catalog.version, version("2026-12-01.1"));

        let dir = tempfile::tempdir().unwrap();
        let store = Store::new(dir.path());
        store.save(&update.bytes, &update.signature).unwrap();
        let embedded = Catalog::new(version("2026-11-30.1"), Content::default());
        let (active, cached) = newest(embedded, store.load(&key.public).ok());
        assert!(cached);
        assert_eq!(active.version, version("2026-12-01.1"));
    }

    #[tokio::test]
    async fn tampered_catalog_is_rejected() {
        let key = TestKey::generate();
        let (mut bytes, sig) = published(&key, "2026-12-01.1");
        let at = bytes.iter().position(|&b| b == b'1').unwrap();
        bytes[at] = b'2';
        let base = serve(files(bytes, sig)).await;
        let err = check(
            &client().unwrap(),
            &base,
            &key.public,
            &version("2026-11-30.1"),
        )
        .await
        .unwrap_err();
        assert!(
            matches!(err, UpdateError::Rejected(LoadError::Signature(_))),
            "{err}"
        );
    }

    #[tokio::test]
    async fn catalog_signed_by_another_key_is_rejected() {
        let key = TestKey::generate();
        let other = TestKey::generate();
        let (bytes, sig) = published(&other, "2026-12-01.1");
        let base = serve(files(bytes, sig)).await;
        let err = check(
            &client().unwrap(),
            &base,
            &key.public,
            &version("2026-11-30.1"),
        )
        .await
        .unwrap_err();
        assert!(matches!(err, UpdateError::Rejected(_)), "{err}");
    }

    #[tokio::test]
    async fn older_or_same_version_is_ignored() {
        let key = TestKey::generate();
        let (bytes, sig) = published(&key, "2026-11-30.1");
        let base = serve(files(bytes, sig)).await;
        let client = client().unwrap();
        for current in ["2026-11-30.1", "2026-11-30.2", "2027-01-01.1"] {
            let result = check(&client, &base, &key.public, &version(current))
                .await
                .unwrap();
            assert!(result.is_none(), "{current}");
        }
    }

    #[tokio::test]
    async fn missing_files_are_an_http_error() {
        let key = TestKey::generate();
        let base = serve(HashMap::new()).await;
        let err = check(
            &client().unwrap(),
            &base,
            &key.public,
            &version("2026-11-30.1"),
        )
        .await
        .unwrap_err();
        assert!(
            matches!(err, UpdateError::Status { status: 404, .. }),
            "{err}"
        );
    }

    #[tokio::test]
    async fn offline_start_uses_cached_or_embedded_copy() {
        // Nothing listens on this port once the listener is dropped.
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}/catalog/", listener.local_addr().unwrap());
        drop(listener);
        let key = TestKey::generate();
        let err = check(
            &client().unwrap(),
            &base,
            &key.public,
            &version("2026-11-30.1"),
        )
        .await
        .unwrap_err();
        assert!(matches!(err, UpdateError::Network(_)), "{err}");

        let embedded = Catalog::new(version("2026-11-30.1"), Content::default());
        let dir = tempfile::tempdir().unwrap();
        let store = Store::new(dir.path());
        let (active, cached) = newest(embedded.clone(), store.load(&key.public).ok());
        assert!(!cached);
        assert_eq!(active, embedded);

        let (bytes, sig) = published(&key, "2026-12-01.1");
        store.save(&bytes, &sig).unwrap();
        let (active, cached) = newest(embedded, store.load(&key.public).ok());
        assert!(cached);
        assert_eq!(active.version, version("2026-12-01.1"));
    }
}
