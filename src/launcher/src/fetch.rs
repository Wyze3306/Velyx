//! Downloads through Windows, with its proxy settings and its certificates.
//!
//! The Xbox servers only answer over plain HTTP. Nothing received here is
//! trusted: `gdk.rs` checks a package while unpacking it, then the signature
//! of the game.
use crate::i18n::t;
use anyhow::{Context, Result, ensure};
use std::path::{Path, PathBuf};

#[derive(Debug, PartialEq)]
struct Address {
    host: String,
    port: u16,
    path: String,
    secure: bool,
}

fn parse(url: &str) -> Option<Address> {
    let (scheme, rest) = url.split_once("://")?;
    let secure = match scheme {
        "https" => true,
        "http" => false,
        _ => return None,
    };
    let (authority, path) = rest.split_once('/').unwrap_or((rest, ""));
    let (host, port) = match authority.split_once(':') {
        Some((host, port)) => (host, port.parse().ok()?),
        None => (authority, if secure { 443 } else { 80 }),
    };
    let named = !host.is_empty()
        && host
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'-'));
    let clean = path.bytes().all(|c| c.is_ascii_graphic());
    (named && clean).then(|| Address {
        host: host.into(),
        port,
        path: format!("/{path}"),
        secure,
    })
}

/// The host an address leads to, when it is one this module can open.
pub fn host(url: &str) -> Option<String> {
    parse(url).map(|a| a.host)
}

/// Where a download waits until it is complete.
pub fn partial(target: &Path) -> PathBuf {
    let mut name = target.as_os_str().to_owned();
    name.push(".part");
    name.into()
}

fn refused(status: u32) -> anyhow::Error {
    anyhow::anyhow!(crate::trf!(
        "The server answered with error {status}.",
        "Le serveur a répondu par l’erreur {status}."
    ))
}

/// An answer that fits in memory.
pub fn get(url: &str, limit: usize) -> Result<Vec<u8>> {
    let mut answer = open(url, 0)?;
    if answer.status != 200 {
        return Err(refused(answer.status));
    }
    let mut body = Vec::new();
    let mut block = vec![0; 64 * 1024];
    loop {
        let read = answer.read(&mut block)?;
        if read == 0 {
            return Ok(body);
        }
        ensure!(
            body.len() + read <= limit,
            t(
                "The server sent too much data.",
                "Le serveur a envoyé trop de données."
            )
        );
        body.extend_from_slice(&block[..read]);
    }
}

/// Save an answer to `target`, continuing an earlier attempt when there is one.
/// `target` only appears once it is complete. `progress` receives the bytes on
/// the disk and the expected total, zero when unknown. Returning false stops
/// there and keeps what has arrived. The result tells whether it is complete.
pub fn download(
    url: &str,
    target: &Path,
    mut progress: impl FnMut(u64, u64) -> bool,
) -> Result<bool> {
    use std::fs::{self, File};
    use std::io::Write;

    let part = partial(target);
    fs::create_dir_all(
        target
            .parent()
            .context(t("Missing folder", "Dossier manquant"))?,
    )?;
    let mut have = part.metadata().map_or(0, |m| m.len());
    let mut answer = open(url, have)?;
    if answer.status == 416 && have > 0 {
        // Nothing left to send. Either the last attempt stopped just before
        // the end, or this file is not the one the server has.
        if answer.range().is_some_and(|(_, total)| total == have) {
            fs::rename(&part, target)?;
            return Ok(true);
        }
        have = 0;
        answer = open(url, 0)?;
    }
    let resumed = match answer.status {
        200 => false,
        206 if have > 0 && answer.range().is_some_and(|(start, _)| start == have) => true,
        status => return Err(refused(status)),
    };
    if !resumed {
        have = 0;
    }
    let total = answer.length().map_or(0, |n| n + have);
    let mut file = File::options()
        .create(true)
        .write(true)
        .truncate(!resumed)
        .open(&part)?;
    if resumed {
        std::io::Seek::seek(&mut file, std::io::SeekFrom::End(0))?;
    }
    let mut block = vec![0; 256 * 1024];
    loop {
        if !progress(have, total) {
            return Ok(false);
        }
        let read = answer.read(&mut block)?;
        if read == 0 {
            break;
        }
        file.write_all(&block[..read])?;
        have += read as u64;
    }
    ensure!(
        total == 0 || have == total,
        t(
            "The connection ended early.",
            "La connexion s’est arrêtée avant la fin."
        )
    );
    file.sync_all()?;
    drop(file);
    fs::rename(&part, target)?;
    Ok(true)
}

/// `bytes 10-99/100` or `bytes */100`, as the first byte and the total.
fn content_range(text: &str) -> Option<(u64, u64)> {
    let (range, total) = text.trim().strip_prefix("bytes ")?.split_once('/')?;
    let start = match range.split_once('-') {
        Some((start, _)) => start.parse().ok()?,
        None => 0,
    };
    Some((start, total.parse().ok()?))
}

fn open(url: &str, from: u64) -> Result<win::Answer> {
    let address = parse(url).context(t("Invalid address", "Adresse incorrecte"))?;
    win::open(&address, from)
}

#[cfg(windows)]
mod win {
    use super::*;
    use std::ffi::c_void;
    use std::ptr::{null, null_mut};
    use windows_sys::{
        Win32::{Foundation::GetLastError, Networking::WinHttp::*},
        w,
    };

    struct Handle(*mut c_void);
    impl Drop for Handle {
        fn drop(&mut self) {
            unsafe {
                WinHttpCloseHandle(self.0);
            }
        }
    }
    impl Handle {
        fn new(raw: *mut c_void) -> Result<Self> {
            if raw.is_null() {
                return Err(problem());
            }
            Ok(Self(raw))
        }
    }

    fn problem() -> anyhow::Error {
        let code = unsafe { GetLastError() };
        let text = match code {
            ERROR_WINHTTP_NAME_NOT_RESOLVED | ERROR_WINHTTP_CANNOT_CONNECT => t(
                "The server cannot be reached. Check your connection.",
                "Serveur injoignable. Vérifie ta connexion.",
            ),
            ERROR_WINHTTP_TIMEOUT => t(
                "The server took too long to answer.",
                "Le serveur a mis trop de temps à répondre.",
            ),
            ERROR_WINHTTP_CONNECTION_ERROR | ERROR_WINHTTP_INVALID_SERVER_RESPONSE => t(
                "The connection was interrupted.",
                "La connexion a été interrompue.",
            ),
            ERROR_WINHTTP_SECURE_FAILURE => t(
                "The secure connection failed.",
                "La connexion sécurisée a échoué.",
            ),
            _ => t("The connection failed.", "La connexion a échoué."),
        };
        anyhow::anyhow!("{text} ({code})")
    }

    /// Fields close in this order, each before the one it was opened from.
    pub struct Answer {
        request: Handle,
        _server: Handle,
        _session: Handle,
        pub status: u32,
    }

    pub fn open(address: &Address, from: u64) -> Result<Answer> {
        let host: Vec<u16> = address.host.encode_utf16().chain([0]).collect();
        let path: Vec<u16> = address.path.encode_utf16().chain([0]).collect();
        let range: Vec<u16> = format!("Range: bytes={from}-\r\n").encode_utf16().collect();
        let flags = WINHTTP_FLAG_REFRESH
            | if address.secure {
                WINHTTP_FLAG_SECURE
            } else {
                0
            };
        // Every string outlives the calls that borrow it.
        unsafe {
            let session = Handle::new(WinHttpOpen(
                w!("Velyx"),
                WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
                null(),
                null(),
                0,
            ))?;
            // A stalled transfer ends as an error instead of a frozen bar.
            WinHttpSetTimeouts(session.0, 15_000, 15_000, 20_000, 20_000);
            let server = Handle::new(WinHttpConnect(session.0, host.as_ptr(), address.port, 0))?;
            let request = Handle::new(WinHttpOpenRequest(
                server.0,
                w!("GET"),
                path.as_ptr(),
                null(),
                null(),
                null(),
                flags,
            ))?;
            let (headers, length) = if from > 0 {
                (range.as_ptr(), range.len() as u32)
            } else {
                (null(), 0)
            };
            if WinHttpSendRequest(request.0, headers, length, null(), 0, 0, 0) == 0
                || WinHttpReceiveResponse(request.0, null_mut()) == 0
            {
                return Err(problem());
            }
            let mut answer = Answer {
                request,
                _server: server,
                _session: session,
                status: 0,
            };
            answer.status = answer
                .header(WINHTTP_QUERY_STATUS_CODE)
                .and_then(|s| s.parse().ok())
                .context(t(
                    "The server sent an unreadable answer.",
                    "Le serveur a envoyé une réponse illisible.",
                ))?;
            Ok(answer)
        }
    }

    impl Answer {
        fn header(&self, name: u32) -> Option<String> {
            let mut text = [0u16; 128];
            let mut size = size_of_val(&text) as u32;
            let found = unsafe {
                WinHttpQueryHeaders(
                    self.request.0,
                    name,
                    null(),
                    text.as_mut_ptr().cast(),
                    &mut size,
                    null_mut(),
                )
            };
            (found != 0).then(|| String::from_utf16_lossy(&text[..size as usize / 2]))
        }

        pub fn length(&self) -> Option<u64> {
            self.header(WINHTTP_QUERY_CONTENT_LENGTH)?.parse().ok()
        }

        pub fn range(&self) -> Option<(u64, u64)> {
            content_range(&self.header(WINHTTP_QUERY_CONTENT_RANGE)?)
        }

        pub fn read(&mut self, block: &mut [u8]) -> Result<usize> {
            let mut read = 0;
            let done = unsafe {
                WinHttpReadData(
                    self.request.0,
                    block.as_mut_ptr().cast(),
                    block.len() as u32,
                    &mut read,
                )
            };
            if done == 0 {
                return Err(problem());
            }
            Ok(read as usize)
        }
    }
}

// The portable build only edits profiles. It never downloads.
#[cfg(not(windows))]
mod win {
    use super::*;

    pub struct Answer {
        pub status: u32,
    }

    pub fn open(address: &Address, _: u64) -> Result<Answer> {
        anyhow::bail!(
            "{} ({}:{}{}, TLS {})",
            t("Windows required", "Windows requis"),
            address.host,
            address.port,
            address.path,
            address.secure
        )
    }

    impl Answer {
        pub fn length(&self) -> Option<u64> {
            None
        }
        pub fn range(&self) -> Option<(u64, u64)> {
            content_range("")
        }
        pub fn read(&mut self, _: &mut [u8]) -> Result<usize> {
            Ok(0)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_are_split_or_refused() {
        let a = parse("http://assets1.xboxlive.com/Z/a b.msixvc");
        assert_eq!(a, None);
        let a = parse("http://assets1.xboxlive.com/Z/1/game.msixvc?x=1").unwrap();
        assert_eq!((a.port, a.secure), (80, false));
        assert_eq!(a.path, "/Z/1/game.msixvc?x=1");
        assert_eq!(parse("https://example.com").unwrap().path, "/");
        assert_eq!(host("http://127.0.0.1:81/a").as_deref(), Some("127.0.0.1"));
        for bad in [
            "ftp://a/b",
            "http://",
            "http://a@b/c",
            "http://a:b/c",
            "http://a/b\r\nX: 1",
            "a/b",
        ] {
            assert_eq!(parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn ranges_are_read_with_or_without_a_start() {
        assert_eq!(content_range("bytes 10-99/100"), Some((10, 100)));
        assert_eq!(content_range("bytes */100"), Some((0, 100)));
        assert_eq!(content_range("bytes 10-99/*"), None);
        assert_eq!(content_range(""), None);
    }

    #[cfg(windows)]
    mod online {
        use super::*;
        use std::fs;
        use std::io::{BufRead, BufReader, Write};
        use std::net::TcpListener;
        use std::thread::JoinHandle;

        /// Answer each request in turn, and return the ranges that were asked for.
        fn server(answers: Vec<String>) -> (String, JoinHandle<Vec<String>>) {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let url = format!("http://{}/game", listener.local_addr().unwrap());
            let worker = std::thread::spawn(move || {
                answers
                    .into_iter()
                    .map(|answer| {
                        let (mut stream, _) = listener.accept().unwrap();
                        let mut range = String::new();
                        for line in BufReader::new(stream.try_clone().unwrap()).lines() {
                            let line = line.unwrap();
                            if line.is_empty() {
                                break;
                            }
                            if let Some(value) = line.strip_prefix("Range: ") {
                                range = value.into();
                            }
                        }
                        stream.write_all(answer.as_bytes()).unwrap();
                        range
                    })
                    .collect()
            });
            (url, worker)
        }

        fn answer(status: &str, headers: &str, length: usize, body: &str) -> String {
            format!(
                "HTTP/1.1 {status}\r\nContent-Length: {length}\r\n{headers}Connection: close\r\n\r\n{body}"
            )
        }

        #[test]
        fn a_download_continues_from_what_is_on_the_disk() {
            let dir = tempfile::tempdir().unwrap();
            let target = dir.path().join("packages/game.msixvc");
            let (url, worker) = server(vec![
                // The first connection drops in the middle.
                answer("200 OK", "", 10, "01234"),
                answer(
                    "206 Partial Content",
                    "Content-Range: bytes 5-9/10\r\n",
                    5,
                    "56789",
                ),
            ]);
            assert!(download(&url, &target, |_, _| true).is_err());
            assert!(!target.exists());
            assert_eq!(fs::read(partial(&target)).unwrap(), b"01234");
            let mut seen = vec![];
            assert!(
                download(&url, &target, |have, total| {
                    seen.push((have, total));
                    true
                })
                .unwrap()
            );
            assert_eq!(fs::read(&target).unwrap(), b"0123456789");
            assert!(!partial(&target).exists());
            assert_eq!((seen[0], *seen.last().unwrap()), ((5, 10), (10, 10)));
            assert_eq!(worker.join().unwrap(), ["", "bytes=5-"]);
        }

        #[test]
        fn a_server_that_cannot_continue_starts_over() {
            let dir = tempfile::tempdir().unwrap();
            let target = dir.path().join("game");
            fs::write(partial(&target), "stale data").unwrap();
            let (url, worker) = server(vec![answer("200 OK", "", 3, "new")]);
            assert!(download(&url, &target, |_, _| true).unwrap());
            assert_eq!(fs::read(&target).unwrap(), b"new");
            worker.join().unwrap();
            // A piece from another place would corrupt the file.
            fs::write(partial(&target), "12345").unwrap();
            let (url, worker) = server(vec![answer(
                "206 Partial Content",
                "Content-Range: bytes 2-9/10\r\n",
                8,
                "23456789",
            )]);
            assert!(download(&url, &target, |_, _| true).is_err());
            assert_eq!(fs::read(partial(&target)).unwrap(), b"12345");
            worker.join().unwrap();
        }

        #[test]
        fn a_file_that_was_already_complete_is_kept() {
            let dir = tempfile::tempdir().unwrap();
            let target = dir.path().join("game");
            let full = |total| {
                let range = format!("Content-Range: bytes */{total}\r\n");
                answer("416 Range Not Satisfiable", &range, 0, "")
            };
            fs::write(partial(&target), "0123").unwrap();
            let (url, worker) = server(vec![full(4)]);
            assert!(download(&url, &target, |_, _| true).unwrap());
            assert_eq!(fs::read(&target).unwrap(), b"0123");
            worker.join().unwrap();
            // Longer than the real file: it cannot be the same one.
            fs::write(partial(&target), "012345").unwrap();
            let (url, worker) = server(vec![full(4), answer("200 OK", "", 4, "abcd")]);
            assert!(download(&url, &target, |_, _| true).unwrap());
            assert_eq!(fs::read(&target).unwrap(), b"abcd");
            assert_eq!(worker.join().unwrap(), ["bytes=6-", ""]);
        }

        #[test]
        fn stopping_keeps_the_part_and_errors_name_the_status() {
            let dir = tempfile::tempdir().unwrap();
            let target = dir.path().join("game");
            let (url, worker) = server(vec![answer("200 OK", "", 4, "0123")]);
            assert!(!download(&url, &target, |have, _| have == 0).unwrap());
            assert_eq!(fs::read(partial(&target)).unwrap(), b"0123");
            assert!(!target.exists());
            worker.join().unwrap();
            let (url, worker) = server(vec![answer("404 Not Found", "", 0, "")]);
            let error = get(&url, 100).unwrap_err().to_string();
            assert!(error.contains("404"), "{error}");
            worker.join().unwrap();
            let (url, worker) = server(vec![answer("200 OK", "", 5, "12345")]);
            assert!(get(&url, 4).is_err());
            worker.join().unwrap();
        }
    }
}
