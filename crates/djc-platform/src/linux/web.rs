//! Downloads. The certificates are part of the game, and the proxy comes from the usual variables.

use std::io::{self, Read};
use std::sync::Arc;
use std::time::Duration;
use ureq::tls::{TlsConfig, TlsProvider};
use ureq::{Agent, BodyReader, http};

pub struct Web(Agent);

/// The body of an answer.
pub struct Reply {
    body: BodyReader<'static>,
    /// 200 for the whole file, 206 for the part that was asked for.
    pub status: u32,
    /// Where the part starts.
    pub from: u64,
}

impl Web {
    pub fn new() -> io::Result<Self> {
        #[expect(deprecated, reason = "the other one needs CMake, and takes minutes to build")]
        let crypto = Arc::new(rustls::crypto::ring::default_provider());
        let tls = TlsConfig::builder().provider(TlsProvider::Rustls).unversioned_rustls_crypto_provider(crypto).build();
        let (short, long) = (Some(Duration::from_secs(15)), Some(Duration::from_secs(20)));
        let web = Agent::config_builder()
            .tls_config(tls)
            .user_agent("DJ Clone")
            // The caller decides what an error is.
            .http_status_as_error(false)
            .timeout_resolve(short)
            .timeout_connect(short)
            .timeout_recv_response(long)
            .timeout_per_read(long)
            .build();
        Ok(Self(web.into()))
    }

    /// Asks for a file, or for the rest of it after `from` bytes. Follows redirects.
    pub fn get(&self, url: &str, from: u64) -> io::Result<Reply> {
        if !["https://", "http://"].iter().any(|s| url.starts_with(s)) {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, format!("{url} is not a web address")));
        }
        let mut request = self.0.get(url);
        if from > 0 {
            request = request.header(http::header::RANGE, format!("bytes={from}-"));
        }
        let answer = request.call().map_err(ureq::Error::into_io)?;
        let status = answer.status().as_u16() as u32;
        let mut start = 0;
        if status == 206 {
            // Such as `bytes 100-199/200`.
            let range = answer.headers().get(http::header::CONTENT_RANGE).and_then(|v| v.to_str().ok());
            let first = range.unwrap_or_default().trim_start_matches("bytes ").split('-').next();
            let unknown = || io::Error::other("the server sent an unknown part");
            start = first.and_then(|s| s.parse().ok()).ok_or_else(unknown)?;
        }
        let body = answer.into_body().into_with_config().limit(u64::MAX).reader();
        Ok(Reply { body, status, from: start })
    }
}

impl Read for Reply {
    fn read(&mut self, to: &mut [u8]) -> io::Result<usize> {
        self.body.read(to)
    }
}
