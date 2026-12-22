//! The smallest HTTP/1.1 server that can carry JSON-RPC.
//!
//! Not a web server. It reads a request line, a header block, and a
//! `Content-Length` body; it writes a status line, three headers, and a body.
//! Everything HTTP offers beyond that — chunked encoding, keep-alive
//! pipelining, compression, ranges — is absent because a JSON-RPC call over
//! loopback needs none of it, and each one would be surface to get wrong.
//!
//! What it *does* take seriously is the two ways a local HTTP server is
//! attacked. Both are handled by [`Request::authorized`] and the bind check in
//! the parent module; see there for why a header is the defence.

use std::io::{BufReader, Read, Write};
use std::net::TcpStream;
use std::time::{Duration, Instant};

/// A cap on the request body.
///
/// A local server still faces a local process sending `Content-Length:
/// 999999999999`. 16 MiB is far past any source file this tool reads in one
/// call.
const MAX_BODY_BYTES: usize = 16 * 1024 * 1024;
const MAX_LINE_BYTES: u64 = 8 * 1024;
const MAX_HEADER_BYTES: usize = 32 * 1024;
const MAX_HEADERS: usize = 100;

#[derive(Debug)]
pub(super) struct Request {
    pub method: String,
    pub target: String,
    pub body: String,
    bearer: Option<String>,
}

#[derive(Debug)]
pub(super) enum RequestError {
    /// The connection ended before a request arrived. Normal: a health checker
    /// opening and closing a socket does this.
    Closed,
    Unauthorized,
    Malformed(String),
    Io(std::io::Error),
}

impl std::fmt::Display for RequestError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Closed => formatter.write_str("the connection closed before a request arrived"),
            Self::Unauthorized => formatter.write_str("authorization required"),
            Self::Malformed(detail) => write!(formatter, "malformed request: {detail}"),
            Self::Io(error) => write!(formatter, "read failed: {error}"),
        }
    }
}

impl Request {
    pub(super) fn read(
        stream: &mut BufReader<&TcpStream>,
        token: &str,
    ) -> Result<Self, RequestError> {
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut line = String::new();
        if read_line(stream, &mut line, deadline)? == 0 {
            return Err(RequestError::Closed);
        }
        let mut parts = line.split_whitespace();
        let (Some(method), Some(target), Some(version)) =
            (parts.next(), parts.next(), parts.next())
        else {
            return Err(RequestError::Malformed("malformed request line".to_owned()));
        };
        if version != "HTTP/1.1" || parts.next().is_some() {
            return Err(RequestError::Malformed("malformed request line".to_owned()));
        }
        let (method, target) = (method.to_owned(), target.to_owned());

        let mut length = 0_usize;
        let mut bearer = None;
        let mut host = None;
        let mut origin = None;
        let mut seen_length = false;
        let mut seen_authorization = false;
        let mut total = line.len();
        let mut count = 0;
        loop {
            let mut header = String::new();
            if read_line(stream, &mut header, deadline)? == 0 {
                return Err(RequestError::Closed);
            }
            total = total.saturating_add(header.len());
            count += 1;
            if total > MAX_HEADER_BYTES || count > MAX_HEADERS {
                return Err(RequestError::Malformed("headers exceed limit".to_owned()));
            }
            let header = header.trim_end_matches(['\r', '\n']);
            if header.is_empty() {
                break;
            }
            let Some((name, value)) = header.split_once(':') else {
                return Err(RequestError::Malformed(format!("bad header: {header}")));
            };
            let value = value.trim();
            match name.trim().to_ascii_lowercase().as_str() {
                "content-length" => {
                    if seen_length {
                        return Err(RequestError::Malformed(
                            "duplicate Content-Length".to_owned(),
                        ));
                    }
                    seen_length = true;
                    length = value.parse().map_err(|_| {
                        RequestError::Malformed(format!("bad Content-Length: {value}"))
                    })?;
                }
                "authorization" => {
                    if seen_authorization {
                        return Err(RequestError::Malformed(
                            "duplicate Authorization".to_owned(),
                        ));
                    }
                    seen_authorization = true;
                    bearer = value.strip_prefix("Bearer ").map(str::to_owned);
                }
                "host" => {
                    if host.replace(value.to_owned()).is_some() {
                        return Err(RequestError::Malformed("duplicate Host".to_owned()));
                    }
                }
                "origin" => {
                    if origin.replace(value.to_owned()).is_some() {
                        return Err(RequestError::Malformed("duplicate Origin".to_owned()));
                    }
                }
                "transfer-encoding" => {
                    return Err(RequestError::Malformed(
                        "unsupported transfer encoding".to_owned(),
                    ));
                }
                _ => {}
            }
        }

        let local = stream.get_ref().local_addr().map_err(RequestError::Io)?;
        let host = host.ok_or_else(|| RequestError::Malformed("missing Host".to_owned()))?;
        let valid_host = host == local.to_string()
            || (local.ip().is_loopback()
                && host.eq_ignore_ascii_case(&format!("localhost:{}", local.port())));
        if !valid_host
            || origin
                .as_ref()
                .is_some_and(|origin| origin != &format!("http://{host}"))
        {
            return Err(RequestError::Malformed("invalid Host or Origin".to_owned()));
        }
        let mut request = Self {
            method,
            target,
            body: String::new(),
            bearer,
        };
        if !request.authorized(token) {
            return Err(RequestError::Unauthorized);
        }

        if length > MAX_BODY_BYTES {
            return Err(RequestError::Malformed(format!(
                "body of {length} bytes exceeds the {MAX_BODY_BYTES}-byte limit"
            )));
        }
        let mut body = vec![0_u8; length];
        let mut offset = 0;
        while offset < body.len() {
            apply_deadline(stream, deadline)?;
            let count = stream.read(&mut body[offset..]).map_err(RequestError::Io)?;
            if count == 0 {
                return Err(RequestError::Closed);
            }
            offset += count;
        }
        let body = String::from_utf8(body)
            .map_err(|error| RequestError::Malformed(format!("body is not UTF-8: {error}")))?;

        request.body = body;
        Ok(request)
    }

    /// Whether this request carries the session token.
    ///
    /// A bearer *header* rather than a query parameter or a cookie, and this is
    /// the whole defence against the two attacks a loopback HTTP server faces.
    /// A page in the user's browser can POST to `127.0.0.1` across origins, and
    /// with a DNS rebind it becomes same-origin with this server and may set
    /// any header it likes. What it still cannot do is know the token, which
    /// is minted per run and printed only to the launching terminal — secrecy
    /// is what holds, not the browser's cross-origin header rules. A token in
    /// the URL or a cookie would travel on the browser's own request and hand
    /// a rebound page exactly what it lacks.
    ///
    /// The comparison is constant-time in the length it shares, so a caller
    /// cannot recover the token a byte at a time from response timing.
    pub(super) fn authorized(&self, token: &str) -> bool {
        let Some(bearer) = &self.bearer else {
            return false;
        };
        if bearer.len() != token.len() {
            return false;
        }
        bearer
            .bytes()
            .zip(token.bytes())
            .fold(0_u8, |difference, (left, right)| {
                difference | (left ^ right)
            })
            == 0
    }
}

fn apply_deadline(stream: &BufReader<&TcpStream>, deadline: Instant) -> Result<(), RequestError> {
    let remaining = deadline
        .checked_duration_since(Instant::now())
        .filter(|time| !time.is_zero())
        .ok_or_else(|| {
            RequestError::Io(std::io::Error::new(
                std::io::ErrorKind::TimedOut,
                "request deadline exceeded",
            ))
        })?;
    stream
        .get_ref()
        .set_read_timeout(Some(remaining))
        .map_err(RequestError::Io)
}

fn read_line(
    stream: &mut BufReader<&TcpStream>,
    line: &mut String,
    deadline: Instant,
) -> Result<usize, RequestError> {
    let mut bytes = Vec::new();
    loop {
        apply_deadline(stream, deadline)?;
        let mut byte = [0];
        let count = stream.read(&mut byte).map_err(RequestError::Io)?;
        if count == 0 {
            if bytes.is_empty() {
                return Ok(0);
            }
            return Err(RequestError::Malformed(
                "incomplete request line".to_owned(),
            ));
        }
        bytes.push(byte[0]);
        if bytes.len() as u64 > MAX_LINE_BYTES {
            return Err(RequestError::Malformed(
                "request line exceeds limit".to_owned(),
            ));
        }
        if byte[0] == b'\n' {
            break;
        }
    }
    let count = bytes.len();
    *line = String::from_utf8(bytes)
        .map_err(|_| RequestError::Malformed("request line is not UTF-8".to_owned()))?;
    Ok(count)
}

/// Writes one response and closes.
pub(super) fn respond(
    stream: &mut TcpStream,
    status: u16,
    reason: &str,
    content_type: &str,
    body: &str,
) -> std::io::Result<()> {
    write!(
        stream,
        "HTTP/1.1 {status} {reason}\r\n\
         Content-Type: {content_type}\r\n\
         Content-Length: {}\r\n\
         Connection: close\r\n\
         X-Content-Type-Options: nosniff\r\n\
         \r\n",
        body.len(),
    )?;
    stream.write_all(body.as_bytes())?;
    stream.flush()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A token in a header cannot be forged by a browser; the check has to be
    /// exact, and absent must not pass.
    #[test]
    fn authorization_requires_the_exact_token() {
        let request = |bearer: Option<&str>| Request {
            method: "POST".to_owned(),
            target: "/".to_owned(),
            body: String::new(),
            bearer: bearer.map(str::to_owned),
        };
        assert!(request(Some("s3cret")).authorized("s3cret"));
        assert!(!request(Some("s3cre")).authorized("s3cret"));
        assert!(!request(Some("s3crea")).authorized("s3cret"));
        assert!(!request(None).authorized("s3cret"));
    }
}
