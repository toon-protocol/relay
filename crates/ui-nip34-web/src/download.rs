//! Downloading one file of a release and checking it (#385).
//!
//! The Releases tab lists, per file, the gateways to try and the SHA-256 the
//! maintainer signed (`docs/nips/nip-releases.md`, "Gateways"). [`download`]
//! asks each in order and keeps the first answer whose bytes hash to it; a
//! gateway that serves anything else is passed over. When none served the
//! signed file the visitor is told which it was: a gateway served other
//! bytes, the gateways answered that they do not have it, or none answered.
//!
//! A release may be 100 MiB, so the bytes are never gathered here: a
//! [`Stream`] hands each chunk over to be hashed as it arrives and keeps the
//! body wherever it likes (the browser keeps it outside this module's
//! memory, as the parts of a `Blob`). Nothing is saved before the hash is
//! checked.

use std::future::Future;

use serde::Deserialize;
use sha2::{Digest, Sha256};

use crate::Error;

/// The most bytes a release's file may be: the NIP's cap on a whole release
/// (100 MiB).
pub const MAX_FILE: u64 = 100 * 1024 * 1024;

/// What a page says after a download whose bytes matched.
pub const VERIFIED: &str = "Saved. Its SHA-256 matches the maintainer's signed release.";
/// What a page says when a gateway served bytes, but none the signed file.
pub const MISMATCH: &str =
    "SHA-256 mismatch: no gateway served the file the maintainer signed. Nothing was saved.";
/// What a page says when no gateway served bytes and at least one answered
/// with an error status (a 404, say).
pub const NOT_SERVED: &str =
    "No gateway served this file: each one that answered returned an error. Nothing was saved.";
/// What a page says when no gateway answered at all.
pub const UNREACHABLE: &str = "No gateway could be reached. Nothing was saved.";

/// One file of a release, as the page's `data-download` attribute names it.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct ReleaseFile {
    /// The name to save it under.
    pub name: String,
    /// The sha256 the maintainer signed, 64 lowercase hex digits.
    pub sha256: String,
    /// The length the maintainer signed, when the event states one.
    #[serde(default)]
    pub size: Option<u64>,
    /// Where it is, in the order to try.
    pub urls: Vec<String>,
}

/// Getting a body from an `https` URL without gathering it: every chunk is
/// shown to `seen` in order, and the whole body comes back as whatever the
/// implementation keeps it in. [`download`] only ever asks for `https` URLs.
pub trait Stream {
    /// The body, as it is kept until it is saved.
    type Body;

    /// The body at `url`, each chunk shown to `seen` first; or
    /// [`Error::Oversized`] past `limit` bytes, [`Error::Refused`] for an
    /// error status, or [`Error::Failed`] for no answer.
    fn get(
        &self,
        url: &str,
        limit: u64,
        seen: &mut dyn FnMut(&[u8]),
    ) -> impl Future<Output = Result<Self::Body, Error>>;
}

/// `file` from the first of its `https` URLs whose bytes hash to its sha256.
/// A gateway is never asked for more than the signed size, nor more than
/// [`MAX_FILE`].
///
/// When no URL serves it, the error says the worst that happened:
/// [`Error::Mismatch`] if any gateway served other bytes, else
/// [`Error::NotServed`] if any answered with an error status, else
/// [`Error::Unreachable`].
pub async fn download<S: Stream>(net: &S, file: &ReleaseFile) -> Result<S::Body, Error> {
    let limit = file.size.unwrap_or(MAX_FILE).min(MAX_FILE);
    let (mut lied, mut refused) = (false, false);
    for url in file.urls.iter().filter(|url| url.starts_with("https://")) {
        let mut hasher = Sha256::new();
        match net.get(url, limit, &mut |chunk| hasher.update(chunk)).await {
            Ok(body) if hex(&hasher.finalize()) == file.sha256 => return Ok(body),
            // Other bytes, or more of them than were signed: not the file.
            Ok(_) | Err(Error::Oversized) => lied = true,
            Err(Error::Refused) => refused = true,
            Err(_) => {}
        }
    }
    Err(if lied {
        Error::Mismatch
    } else if refused {
        Error::NotServed
    } else {
        Error::Unreachable
    })
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use crate::testing::Table;

    use super::*;

    /// The fake network, remembering what it was asked for. A host named
    /// `refusing.test` answers every request with an HTTP error.
    struct Asked {
        table: Table,
        urls: RefCell<Vec<String>>,
    }

    impl Stream for Asked {
        type Body = Vec<u8>;

        async fn get(
            &self,
            url: &str,
            limit: u64,
            seen: &mut dyn FnMut(&[u8]),
        ) -> Result<Vec<u8>, Error> {
            self.urls.borrow_mut().push(url.to_owned());
            if url.starts_with("https://refusing.test/") {
                return Err(Error::Refused);
            }
            self.table.get(url, limit, seen).await
        }
    }

    fn network(entries: &[(&str, &[u8])]) -> Asked {
        Asked {
            table: Table(
                entries
                    .iter()
                    .map(|(url, bytes)| ((*url).to_owned(), bytes.to_vec()))
                    .collect(),
            ),
            urls: RefCell::new(Vec::new()),
        }
    }

    const BUNDLE: &[u8] = b"hello world";
    /// `printf 'hello world' | sha256sum`.
    const BUNDLE_SHA: &str = "b94d27b9934d3e08a52e52d7da7dabfac484efe37a5380ee9088f7ace2efcde9";

    fn file(urls: &[&str]) -> ReleaseFile {
        ReleaseFile {
            name: "proj-v1.bundle".into(),
            sha256: BUNDLE_SHA.into(),
            size: Some(BUNDLE.len() as u64),
            urls: urls.iter().map(|url| (*url).to_owned()).collect(),
        }
    }

    #[tokio::test]
    async fn gateways_are_tried_in_order_and_a_liar_is_passed_over() {
        let net = network(&[
            ("https://liar.test/tx", b"hello w0rld"),
            ("https://honest.test/tx", BUNDLE),
            ("https://never.test/tx", BUNDLE),
            ("http://insecure.test/tx", BUNDLE),
        ]);
        let urls = [
            "https://gone.test/tx",
            "http://insecure.test/tx",
            "https://liar.test/tx",
            "https://honest.test/tx",
            "https://never.test/tx",
        ];
        let body = download(&net, &file(&urls)).await.unwrap();
        assert_eq!(body, BUNDLE);
        // Plain http is never asked, and nothing is asked after the match.
        assert_eq!(
            *net.urls.borrow(),
            [
                "https://gone.test/tx",
                "https://liar.test/tx",
                "https://honest.test/tx"
            ]
        );
    }

    #[tokio::test]
    async fn a_file_no_gateway_serves_as_signed_is_a_mismatch() {
        let net = network(&[
            ("https://liar.test/tx", b"hello w0rld"),
            // The signed bytes and more: over the signed size.
            ("https://long.test/tx", b"hello world and then some"),
        ]);
        for url in ["https://liar.test/tx", "https://long.test/tx"] {
            let refused = download(&net, &file(&["https://gone.test/tx", url]))
                .await
                .unwrap_err();
            assert_eq!(refused, Error::Mismatch, "{url}");
            assert_eq!(refused.to_string(), MISMATCH);
        }
        // A gateway that has no such file does not make the lie less of one.
        let urls = ["https://refusing.test/tx", "https://liar.test/tx"];
        let refused = download(&net, &file(&urls)).await.unwrap_err();
        assert_eq!(refused, Error::Mismatch);
    }

    #[tokio::test]
    async fn a_file_every_gateway_answers_for_with_an_error_is_not_served() {
        let net = network(&[]);
        // One gateway says it has no such file; the other says nothing.
        let urls = ["https://gone.test/tx", "https://refusing.test/tx"];
        let refused = download(&net, &file(&urls)).await.unwrap_err();
        assert_eq!(refused, Error::NotServed);
        assert_eq!(
            refused.to_string(),
            "No gateway served this file: each one that answered returned an error. \
             Nothing was saved."
        );
        assert_eq!(refused.to_string(), NOT_SERVED);
        assert_eq!(*net.urls.borrow(), urls);
    }

    #[tokio::test]
    async fn a_file_no_gateway_answers_for_is_unreachable() {
        let net = network(&[("http://insecure.test/tx", BUNDLE)]);
        for urls in [
            &["https://gone.test/tx", "http://insecure.test/tx"][..],
            &[],
        ] {
            let refused = download(&net, &file(urls)).await.unwrap_err();
            assert_eq!(refused, Error::Unreachable);
            assert_eq!(refused.to_string(), UNREACHABLE);
        }
        assert_eq!(*net.urls.borrow(), ["https://gone.test/tx"]);
    }

    #[tokio::test]
    async fn a_file_with_no_signed_size_is_capped_at_a_whole_release() {
        let net = network(&[("https://a.test/tx", BUNDLE)]);
        let mut unsized_file = file(&["https://a.test/tx"]);
        unsized_file.size = None;
        assert_eq!(download(&net, &unsized_file).await.unwrap(), BUNDLE);
        // A signed size past the cap asks for no more than the cap.
        unsized_file.size = Some(u64::MAX);
        assert_eq!(download(&net, &unsized_file).await.unwrap(), BUNDLE);
    }

    #[test]
    fn the_pages_attribute_reads_as_a_file() {
        let read: ReleaseFile = serde_json::from_str(
            r#"{"name":"proj-v1.bundle","sha256":"b94d27b9934d3e08a52e52d7da7dabfac484efe37a5380ee9088f7ace2efcde9","size":11,"urls":["https://a.test/tx"]}"#,
        )
        .unwrap();
        assert_eq!(read, file(&["https://a.test/tx"]));
        let bare: ReleaseFile =
            serde_json::from_str(r#"{"name":"n","sha256":"00","size":null,"urls":[]}"#).unwrap();
        assert_eq!(bare.size, None);
    }
}
