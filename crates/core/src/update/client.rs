//! The requests: what the newest release is, and its installer.

use std::time::Duration;

use reqwest::{Response, StatusCode};
use serde::Deserialize;

use super::{setup_file_name, Notes, Offer, UpdateError, VerifiedSetup, Version};

const FEED_URL: &str = "https://api.github.com/repos/ThuanTran260/git-canvas/releases/latest";
const FILES_URL: &str = "https://github.com/ThuanTran260/git-canvas/releases/download";
/// One base64 minisign public key per line; `#` starts a comment.
const BUILT_IN_KEYS: &str = include_str!("../../../../packaging/update-keys.txt");

const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
const RELEASE_TIMEOUT: Duration = Duration::from_secs(15);
const STALL_TIMEOUT: Duration = Duration::from_secs(30);
const MAX_RELEASE_BYTES: u64 = 1024 * 1024;
const MAX_SETUP_BYTES: u64 = 64 * 1024 * 1024;
const MAX_SIGNATURE_BYTES: u64 = 4096;

#[derive(Debug, Clone)]
pub struct UpdateClient {
    http: reqwest::Client,
    feed_url: String,
    files_url: String,
    keys: Vec<String>,
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    body: Option<String>,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    size: u64,
    state: String,
}

fn keys_in(text: &str) -> Vec<String> {
    // A byte order mark would turn the first comment into a key.
    text.strip_prefix('\u{feff}')
        .unwrap_or(text)
        .lines()
        .filter_map(|line| line.split('#').next())
        .map(str::trim)
        .filter(|key| !key.is_empty())
        .map(str::to_string)
        .collect()
}

fn failure(error: reqwest::Error) -> UpdateError {
    if error.is_timeout() && !error.is_connect() {
        UpdateError::Stalled
    } else {
        UpdateError::Network
    }
}

/// The body, but never more than `limit` bytes of it in memory.
async fn read_body(
    mut response: Response,
    limit: u64,
    mut on_length: impl FnMut(u64) + Send,
) -> Result<Vec<u8>, UpdateError> {
    if response.content_length().is_some_and(|length| length > limit) {
        return Err(UpdateError::TooLarge);
    }
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(failure)? {
        if (body.len() + chunk.len()) as u64 > limit {
            return Err(UpdateError::TooLarge);
        }
        body.extend_from_slice(&chunk);
        on_length(body.len() as u64);
    }
    Ok(body)
}

impl UpdateClient {
    /// The client for the releases of this app; `None` while `packaging/update-keys.txt` has no
    /// key, so that such a build sends no request.
    pub fn github() -> Result<Option<Self>, String> {
        let keys = keys_in(BUILT_IN_KEYS);
        if keys.is_empty() {
            return Ok(None);
        }
        Self::new(FEED_URL.into(), FILES_URL.into(), keys, STALL_TIMEOUT, true).map(Some)
    }

    /// `stall` ends a transfer that stops; there is no limit on the whole download.
    pub fn new(
        feed_url: String,
        files_url: String,
        keys: Vec<String>,
        stall: Duration,
        https_only: bool,
    ) -> Result<Self, String> {
        let mut builder = reqwest::Client::builder()
            .user_agent("github-contribution-filler")
            .connect_timeout(CONNECT_TIMEOUT)
            .read_timeout(stall)
            .https_only(https_only);
        // Plain HTTP is only ever a server on this machine (tests, rehearsal): never proxy it.
        if !https_only {
            builder = builder.no_proxy();
        }
        let http = builder.build().map_err(|e| e.to_string())?;
        Ok(Self { http, feed_url, files_url, keys })
    }

    /// The newest release, if it is higher than `running` and has both of its files.
    pub async fn find(&self, running: Version) -> Result<Option<Offer>, UpdateError> {
        let response = self
            .http
            .get(&self.feed_url)
            .header(reqwest::header::ACCEPT, "application/vnd.github+json")
            .timeout(RELEASE_TIMEOUT)
            .send()
            .await
            // However a check fails, no download "stopped halfway".
            .map_err(|_| UpdateError::Network)?;
        // The answer of a repository without a release.
        if response.status() == StatusCode::NOT_FOUND {
            return Ok(None);
        }
        let response = response.error_for_status().map_err(|_| UpdateError::Network)?;
        let body = read_body(response, MAX_RELEASE_BYTES, |_| {})
            .await
            .map_err(|_| UpdateError::Network)?;
        let release: Release = serde_json::from_slice(&body).map_err(|_| UpdateError::Network)?;

        let Some(version) = Version::from_tag(&release.tag_name).filter(|v| *v > running) else {
            return Ok(None);
        };
        let uploaded = |name: &str| {
            release.assets.iter().find(|asset| asset.name == name && asset.state == "uploaded")
        };
        let name = setup_file_name(version);
        let (Some(setup), Some(_)) = (uploaded(&name), uploaded(&format!("{name}.minisig"))) else {
            return Ok(None);
        };
        Ok(Some(Offer {
            version,
            notes: Notes::parse(release.body.as_deref().unwrap_or_default()),
            size: setup.size,
        }))
    }

    /// Downloads the installer of `offer` into memory and verifies it. `on_percent` hears every
    /// new whole number.
    pub async fn download(
        &self,
        offer: &Offer,
        mut on_percent: impl FnMut(u8) + Send,
    ) -> Result<VerifiedSetup, UpdateError> {
        if offer.size > MAX_SETUP_BYTES {
            return Err(UpdateError::TooLarge);
        }
        // Built from the version, not taken from the release answer.
        let url = format!(
            "{}/v{}/{}",
            self.files_url,
            offer.version,
            setup_file_name(offer.version)
        );
        let signature = self.get(&format!("{url}.minisig")).await?;
        let signature = read_body(signature, MAX_SIGNATURE_BYTES, |_| {}).await?;

        let mut shown = 0;
        let setup = read_body(self.get(&url).await?, offer.size, |length| {
            // `length` never exceeds `offer.size`, so this stays within 0..=100.
            let percent = (length * 100 / offer.size.max(1)) as u8;
            if percent != shown {
                shown = percent;
                on_percent(percent);
            }
        })
        .await?;
        if (setup.len() as u64) < offer.size {
            return Err(UpdateError::Network);
        }
        let signature = std::str::from_utf8(&signature).map_err(|_| UpdateError::BadSignature)?;
        VerifiedSetup::verify(setup, signature, &self.keys, offer.version)
    }

    async fn get(&self, url: &str) -> Result<Response, UpdateError> {
        let response = self.http.get(url).send().await.map_err(failure)?;
        response.error_for_status().map_err(failure)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::update::fixtures::{test_key, SETUP, SIGNATURE};
    use std::io::{Read, Write};
    use std::net::{TcpListener, TcpStream};
    use std::sync::{Arc, Mutex};
    use std::time::Instant;

    /// For the tests of a server that says nothing.
    const STALL: Duration = Duration::from_millis(300);
    /// For all others: a busy machine is not a server that has stopped.
    const PATIENT: Duration = Duration::from_secs(10);

    #[derive(Clone)]
    struct Reply {
        status: &'static str,
        body: Vec<u8>,
        /// `None` sends no `Content-Length`: the body ends when the connection closes.
        length: Option<usize>,
        /// Keeps the connection open and silent after the body.
        hang: bool,
        /// Reads the request and then says nothing at all.
        silent: bool,
    }

    fn ok(body: impl Into<Vec<u8>>) -> Reply {
        let body = body.into();
        Reply { status: "200 OK", length: Some(body.len()), body, hang: false, silent: false }
    }

    fn silence() -> Reply {
        Reply { silent: true, ..ok("") }
    }

    fn not_found() -> Reply {
        Reply { status: "404 Not Found", ..ok("") }
    }

    /// `route` gets the head of the request: its first line and its headers.
    fn answer(mut stream: TcpStream, route: &dyn Fn(&str) -> Reply) {
        stream.set_nonblocking(false).expect("blocking stream");
        stream.set_read_timeout(Some(Duration::from_secs(5))).expect("timeout");
        let mut request = Vec::new();
        let mut buffer = [0u8; 1024];
        while !request.windows(4).any(|end| end == b"\r\n\r\n") && request.len() < 16 * 1024 {
            match stream.read(&mut buffer) {
                Ok(0) | Err(_) => break,
                Ok(read) => request.extend_from_slice(&buffer[..read]),
            }
        }
        let reply = route(&String::from_utf8_lossy(&request));
        if reply.silent {
            std::thread::sleep(Duration::from_secs(5));
            return;
        }
        let length = reply.length.map(|n| format!("Content-Length: {n}\r\n")).unwrap_or_default();
        let head = format!("HTTP/1.1 {}\r\n{length}Connection: close\r\n\r\n", reply.status);
        // The client may hang up early; that is part of several tests.
        let _ = stream.write_all(head.as_bytes());
        for piece in reply.body.chunks(reply.body.len().div_ceil(4).max(1)) {
            let _ = stream.write_all(piece);
            let _ = stream.flush();
            std::thread::sleep(Duration::from_millis(10));
        }
        if reply.hang {
            std::thread::sleep(Duration::from_secs(5));
        }
    }

    /// A local server for at most `requests` requests, gone after 10 s at the latest. `route` gets
    /// the path; the second value lists the paths asked for.
    fn serve(
        requests: usize,
        route: impl Fn(&str) -> Reply + Send + 'static,
    ) -> (String, Arc<Mutex<Vec<String>>>) {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let log = seen.clone();
        let url = serve_heads(requests, move |head| {
            let path = head.split_whitespace().nth(1).unwrap_or_default().to_string();
            log.lock().expect("seen").push(path.clone());
            route(&path)
        });
        (url, seen)
    }

    /// As `serve`, with `route` getting the whole head of a request.
    fn serve_heads(requests: usize, route: impl Fn(&str) -> Reply + Send + 'static) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        listener.set_nonblocking(true).expect("nonblocking");
        let url = format!("http://{}", listener.local_addr().expect("address"));
        std::thread::spawn(move || {
            let deadline = Instant::now() + Duration::from_secs(10);
            let mut served = 0;
            while served < requests && Instant::now() < deadline {
                match listener.accept() {
                    Ok((stream, _)) => {
                        answer(stream, &route);
                        served += 1;
                    }
                    Err(_) => std::thread::sleep(Duration::from_millis(5)),
                }
            }
        });
        url
    }

    fn client_for(url: &str, https_only: bool) -> UpdateClient {
        client_waiting(url, https_only, PATIENT)
    }

    fn client_waiting(url: &str, https_only: bool, stall: Duration) -> UpdateClient {
        UpdateClient::new(
            format!("{url}/feed"),
            format!("{url}/files"),
            vec![test_key()],
            stall,
            https_only,
        )
        .expect("client")
    }

    fn version(text: &str) -> Version {
        Version::parse(text).expect(text)
    }

    /// A release answer as GitHub words it, with `(name, state)` assets.
    fn release(assets: &[(&str, &str)]) -> Reply {
        let assets: Vec<_> = assets
            .iter()
            .map(|(name, state)| {
                serde_json::json!({
                    "name": name,
                    "state": state,
                    "size": SETUP.len(),
                    "browser_download_url": "http://127.0.0.1:1/not-used",
                })
            })
            .collect();
        ok(serde_json::json!({
            "tag_name": "v9.9.9",
            "body": "## Tiếng Việt\n- Mới\n## English\n- New\n",
            "assets": assets,
        })
        .to_string())
    }

    const SETUP_NAME: &str = "GitHub-Contribution-Filler-Setup-9.9.9.exe";
    const SIGNATURE_NAME: &str = "GitHub-Contribution-Filler-Setup-9.9.9.exe.minisig";

    fn full_release() -> Reply {
        release(&[(SETUP_NAME, "uploaded"), (SIGNATURE_NAME, "uploaded")])
    }

    fn offer(size: u64) -> Offer {
        Offer { version: version("9.9.9"), notes: Notes::default(), size }
    }

    /// Serves `setup` and `signature` under their release paths.
    fn files(setup: Reply, signature: Reply) -> (String, Arc<Mutex<Vec<String>>>) {
        let name = setup_file_name(version("9.9.9"));
        serve(2, move |path| {
            if path == format!("/files/v9.9.9/{name}") {
                setup.clone()
            } else if path == format!("/files/v9.9.9/{name}.minisig") {
                signature.clone()
            } else {
                not_found()
            }
        })
    }

    async fn download(
        setup: Reply,
        signature: Reply,
        stall: Duration,
    ) -> Result<VerifiedSetup, UpdateError> {
        let (url, _) = files(setup, signature);
        client_waiting(&url, false, stall).download(&offer(SETUP.len() as u64), |_| {}).await
    }

    /// The desktop runs these futures on a thread pool.
    fn require_send<T: Send>(value: T) -> T {
        value
    }

    #[test]
    fn keys_are_the_lines_that_are_not_comments() {
        assert_eq!(keys_in("# owner's key\r\n\r\n  abc+/=  \r\ndef # old\n"), ["abc+/=", "def"]);
        assert!(keys_in("# only a comment\n").is_empty());
        // An editor may put a byte order mark in front.
        assert!(keys_in("\u{feff}# only a comment\r\n").is_empty());
        assert_eq!(keys_in("\u{feff}abc\n"), ["abc"]);
    }

    #[tokio::test]
    async fn the_user_agent_names_the_app_and_no_version() {
        let agents = Arc::new(Mutex::new(Vec::new()));
        let log = agents.clone();
        let url = serve_heads(2, move |head| {
            let agent = head
                .lines()
                .filter_map(|line| line.split_once(':'))
                .find(|(name, _)| name.eq_ignore_ascii_case("user-agent"))
                .map(|(_, value)| value.trim().to_string());
            log.lock().expect("agents").push(agent);
            not_found()
        });
        let client = client_for(&url, false);
        // The check and the download. Neither says which version asks: the version this crate has is
        // not the one of the app.
        let _ = client.find(version("1.0.0")).await;
        let _ = client.download(&offer(SETUP.len() as u64), |_| {}).await;
        let expected = Some("github-contribution-filler".to_string());
        assert_eq!(*agents.lock().expect("agents"), [expected.clone(), expected]);
    }

    #[tokio::test]
    async fn finds_only_a_higher_version() {
        let (url, seen) = serve(3, |_| full_release());
        let client = client_for(&url, false);
        let found = require_send(client.find(version("9.9.8"))).await.expect("find").expect("offer");
        assert_eq!(found.version, version("9.9.9"));
        assert_eq!(found.size, SETUP.len() as u64);
        assert_eq!((found.notes.vi, found.notes.en), (vec!["Mới".into()], vec!["New".into()]));
        for running in ["9.9.9", "10.0.0"] {
            assert_eq!(client.find(version(running)).await, Ok(None), "{running}");
        }
        assert_eq!(*seen.lock().expect("seen"), ["/feed", "/feed", "/feed"]);
    }

    #[tokio::test]
    async fn a_release_without_its_files_is_no_offer() {
        for (what, reply) in [
            ("no setup", release(&[(SIGNATURE_NAME, "uploaded")])),
            ("no signature", release(&[(SETUP_NAME, "uploaded")])),
            ("setup still uploading", release(&[(SETUP_NAME, "open"), (SIGNATURE_NAME, "uploaded")])),
            ("signature still uploading", release(&[(SETUP_NAME, "uploaded"), (SIGNATURE_NAME, "open")])),
            ("no release", not_found()),
        ] {
            let (url, seen) = serve(1, move |_| reply.clone());
            assert_eq!(client_for(&url, false).find(version("1.0.0")).await, Ok(None), "{what}");
            assert_eq!(seen.lock().expect("seen").len(), 1, "{what}");
        }
    }

    #[tokio::test]
    async fn a_login_page_is_no_release() {
        // A good release behind 2 MiB of padding: only the size limit refuses it.
        let padded = [vec![b' '; 2 * 1024 * 1024], full_release().body].concat();
        for reply in [
            ok("<html><body>Sign in to the hotel Wi-Fi</body></html>"),
            ok("{}"),
            ok(padded),
            Reply { status: "403 Forbidden", ..ok("rate limited") },
        ] {
            let (url, _) = serve(1, move |_| reply.clone());
            assert_eq!(
                client_for(&url, false).find(version("1.0.0")).await,
                Err(UpdateError::Network)
            );
        }
    }

    #[tokio::test]
    async fn a_good_download_is_verified() {
        let (url, _) = files(ok(SETUP), ok(SIGNATURE));
        let client = client_for(&url, false);
        let offer = offer(SETUP.len() as u64);
        let mut percents = Vec::new();
        let setup = require_send(client.download(&offer, |percent| percents.push(percent)))
            .await
            .expect("verified");

        assert!(percents.windows(2).all(|pair| pair[0] < pair[1]), "{percents:?}");
        assert_eq!(percents.last(), Some(&100));
        assert_eq!(setup.version(), version("9.9.9"));
        assert_eq!(
            format!("{setup:?}"),
            format!("VerifiedSetup {{ version: {:?}, len: {} }}", setup.version(), SETUP.len())
        );
        let dir = tempfile::tempdir().expect("temp dir");
        let file = dir.path().join("setup.exe");
        setup.clone().write_to(&file).expect("write");
        assert_eq!(std::fs::read(&file).expect("read"), SETUP);
    }

    #[tokio::test]
    async fn a_bad_download_is_refused() {
        let page = format!("<html>{}</html>", "x".repeat(SETUP.len() - 13));
        assert_eq!(page.len(), SETUP.len());
        let longer = [SETUP, b"!"].concat();
        let half = SETUP[..SETUP.len() / 2].to_vec();
        for (what, setup, signature, error) in [
            ("a web page", ok(page), ok(SIGNATURE), UpdateError::BadSignature),
            ("a web page as signature", ok(SETUP), ok("<html>"), UpdateError::BadSignature),
            ("a short body", ok(half.clone()), ok(SIGNATURE), UpdateError::Network),
            (
                "a cut connection",
                Reply { length: Some(SETUP.len()), ..ok(half.clone()) },
                ok(SIGNATURE),
                UpdateError::Network,
            ),
            ("a long body", ok(longer.clone()), ok(SIGNATURE), UpdateError::TooLarge),
            (
                "a long body without a length",
                Reply { length: None, ..ok(longer.clone()) },
                ok(SIGNATURE),
                UpdateError::TooLarge,
            ),
            ("a huge signature", ok(SETUP), ok(vec![b'a'; 4097]), UpdateError::TooLarge),
            ("no signature file", ok(SETUP), not_found(), UpdateError::Network),
            ("no setup file", not_found(), ok(SIGNATURE), UpdateError::Network),
        ] {
            assert_eq!(download(setup, signature, PATIENT).await.map(|_| ()), Err(error), "{what}");
        }

        // Refused before anything is asked for.
        let (url, seen) = files(ok(SETUP), ok(SIGNATURE));
        let huge = offer(64 * 1024 * 1024 + 1);
        assert_eq!(
            client_for(&url, false).download(&huge, |_| {}).await.map(|_| ()),
            Err(UpdateError::TooLarge)
        );
        assert!(seen.lock().expect("seen").is_empty());

        for (what, setup) in [
            ("stops in the body", Reply { length: Some(SETUP.len()), hang: true, ..ok(half) }),
            ("stops before the body", Reply { length: Some(SETUP.len()), hang: true, ..ok("") }),
        ] {
            let started = Instant::now();
            assert_eq!(
                download(setup, ok(SIGNATURE), STALL).await.map(|_| ()),
                Err(UpdateError::Stalled),
                "{what}"
            );
            assert!(started.elapsed() < Duration::from_secs(3), "{what}");
        }
    }

    #[tokio::test]
    async fn a_server_that_never_answers_is_given_up() {
        let (url, seen) = serve(1, |_| silence());
        let started = Instant::now();
        // A check that fails is never "the download stopped": nothing was being downloaded.
        assert_eq!(
            client_waiting(&url, false, STALL).find(version("1.0.0")).await,
            Err(UpdateError::Network)
        );
        assert!(started.elapsed() < Duration::from_secs(3));
        assert_eq!(seen.lock().expect("seen").len(), 1);

        for (what, setup, signature) in [
            ("at the signature", ok(SETUP), silence()),
            ("at the setup", silence(), ok(SIGNATURE)),
        ] {
            let started = Instant::now();
            assert_eq!(
                download(setup, signature, STALL).await.map(|_| ()),
                Err(UpdateError::Stalled),
                "{what}"
            );
            assert!(started.elapsed() < Duration::from_secs(3), "{what}");
        }
    }

    #[tokio::test]
    async fn plain_http_is_refused_when_https_only() {
        let (url, seen) = serve(1, |_| full_release());
        let client = client_for(&url, true);
        assert_eq!(client.find(version("1.0.0")).await, Err(UpdateError::Network));
        assert_eq!(
            client.download(&offer(SETUP.len() as u64), |_| {}).await.map(|_| ()),
            Err(UpdateError::Network)
        );
        assert!(seen.lock().expect("seen").is_empty());
    }
}
