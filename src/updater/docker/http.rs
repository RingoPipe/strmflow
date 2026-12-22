use anyhow::{anyhow, bail, Context, Result};
use serde_json::Value;
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncReadExt};

pub(crate) const MAX_HTTP_HEADER_BYTES: usize = 64 * 1024;
const MAX_CHUNK_LINE_BYTES: usize = 8 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ParsedResponseHead {
    status: u16,
    content_length: Option<usize>,
    is_chunked: bool,
}

fn parse_chunk_size(line: &[u8]) -> Result<usize> {
    let text = std::str::from_utf8(line).context("invalid UTF-8 in HTTP chunk size")?;
    let size_token = text.split(';').next().unwrap_or("").trim();
    if size_token.is_empty() || !size_token.bytes().all(|b| b.is_ascii_hexdigit()) {
        bail!("invalid hex chunk size '{}'", size_token);
    }
    usize::from_str_radix(size_token, 16)
        .with_context(|| format!("invalid hex chunk size '{}'", size_token))
}

async fn read_crlf_line_bounded<R: AsyncBufRead + Unpin>(
    reader: &mut R,
    max_bytes: usize,
    out: &mut Vec<u8>,
    limit_label: &str,
) -> Result<Option<usize>> {
    out.clear();
    let mut consumed_total = 0usize;
    loop {
        let avail = reader.fill_buf().await?;
        if avail.is_empty() {
            if out.is_empty() {
                return Ok(None);
            }
            bail!("premature EOF while reading {}", limit_label);
        }

        let newline_pos = avail.iter().position(|&b| b == b'\n');
        let take = match newline_pos {
            Some(idx) => idx + 1,
            None => avail.len(),
        };
        let next_total = consumed_total
            .checked_add(take)
            .ok_or_else(|| anyhow!("{} size overflow", limit_label))?;
        if next_total > max_bytes {
            bail!(
                "{} exceeds maximum size limit of {} bytes",
                limit_label,
                max_bytes
            );
        }

        out.extend_from_slice(&avail[..take]);
        reader.consume(take);
        consumed_total = next_total;

        if newline_pos.is_some() {
            if !out.ends_with(b"\r\n") {
                bail!("malformed line ending in {}", limit_label);
            }
            out.truncate(out.len() - 2);
            return Ok(Some(consumed_total));
        }
    }
}

fn parse_status_line(raw_line: &[u8]) -> Result<u16> {
    let status_line =
        std::str::from_utf8(raw_line).context("invalid UTF-8 in Docker HTTP response")?;
    let mut status_parts = status_line.split_whitespace();
    let version = status_parts.next().unwrap_or("");
    let Some(status_str) = status_parts.next() else {
        bail!("missing HTTP status code in '{}'", status_line);
    };
    if !version.starts_with("HTTP/") {
        bail!("invalid HTTP version in status line '{}'", status_line);
    }
    status_str
        .parse::<u16>()
        .with_context(|| format!("invalid HTTP status code in '{}'", status_line))
}

fn parse_header_line(
    raw_line: &[u8],
    content_length: &mut Option<usize>,
    is_chunked: &mut bool,
) -> Result<()> {
    let line = std::str::from_utf8(raw_line).context("invalid UTF-8 in Docker HTTP response")?;
    let Some((k, v)) = line.split_once(':') else {
        bail!("malformed HTTP header line '{}'", line);
    };
    let name = k.trim();
    if name.is_empty() {
        bail!("empty HTTP header name in '{}'", line);
    }
    let val = v.trim();
    if name.eq_ignore_ascii_case("content-length") {
        if val.is_empty() || !val.bytes().all(|b| b.is_ascii_digit()) {
            bail!("invalid Content-Length header '{}'", val);
        }
        let parsed = val
            .parse::<usize>()
            .with_context(|| format!("invalid Content-Length header '{}'", val))?;
        if let Some(prev) = *content_length {
            if prev != parsed {
                bail!(
                    "conflicting Content-Length headers ({} vs {})",
                    prev,
                    parsed
                );
            }
        }
        *content_length = Some(parsed);
    } else if name.eq_ignore_ascii_case("transfer-encoding")
        && val
            .split(',')
            .any(|token| token.trim().eq_ignore_ascii_case("chunked"))
    {
        *is_chunked = true;
    }
    Ok(())
}

async fn read_http_response_head<R: AsyncBufRead + Unpin>(
    reader: &mut R,
    max_header_bytes: usize,
) -> Result<ParsedResponseHead> {
    let mut total_header_bytes = 0usize;
    let mut line_buf = Vec::new();

    loop {
        let remaining_budget = max_header_bytes.saturating_sub(total_header_bytes);
        if remaining_budget == 0 {
            bail!(
                "HTTP response headers exceed maximum size limit of {} bytes",
                max_header_bytes
            );
        }
        let Some(status_bytes) =
            read_crlf_line_bounded(reader, remaining_budget, &mut line_buf, "HTTP status line")
                .await?
        else {
            if total_header_bytes == 0 {
                bail!("Docker Engine 提前关闭连接，未返回 HTTP 响应");
            }
            bail!("malformed or incomplete HTTP response from Docker Engine");
        };
        total_header_bytes += status_bytes;

        let status = parse_status_line(&line_buf)?;
        let is_interim = (100..200).contains(&status);
        let mut content_length: Option<usize> = None;
        let mut is_chunked = false;

        loop {
            let remaining = max_header_bytes.saturating_sub(total_header_bytes);
            if remaining == 0 {
                bail!(
                    "HTTP response headers exceed maximum size limit of {} bytes",
                    max_header_bytes
                );
            }
            let Some(line_bytes) =
                read_crlf_line_bounded(reader, remaining, &mut line_buf, "HTTP response headers")
                    .await?
            else {
                bail!("malformed or incomplete HTTP response from Docker Engine");
            };
            total_header_bytes += line_bytes;

            if line_buf.is_empty() {
                break;
            }
            if is_interim {
                let _ = std::str::from_utf8(&line_buf)
                    .context("invalid UTF-8 in Docker HTTP response")?;
            } else {
                parse_header_line(&line_buf, &mut content_length, &mut is_chunked)?;
            }
        }

        // Skip leading 1xx interim header blocks (e.g. 100 Continue) before reading the final response.
        if is_interim {
            continue;
        }

        return Ok(ParsedResponseHead {
            status,
            content_length,
            is_chunked,
        });
    }
}

async fn read_chunked_trailers<R: AsyncBufRead + Unpin>(
    reader: &mut R,
    max_trailer_bytes: usize,
) -> Result<()> {
    let mut total_bytes = 0usize;
    let mut line_buf = Vec::new();
    loop {
        let remaining = max_trailer_bytes.saturating_sub(total_bytes);
        if remaining == 0 {
            bail!(
                "HTTP chunked trailers exceed maximum size limit of {} bytes",
                max_trailer_bytes
            );
        }
        let Some(consumed) =
            read_crlf_line_bounded(reader, remaining, &mut line_buf, "HTTP chunked trailer")
                .await?
        else {
            bail!("unterminated HTTP chunked trailer");
        };
        total_bytes += consumed;
        if line_buf.is_empty() {
            return Ok(());
        }
        let Ok(line_str) = std::str::from_utf8(&line_buf) else {
            bail!("malformed HTTP chunked trailer");
        };
        let Some((name, _)) = line_str.split_once(':') else {
            bail!("malformed HTTP chunked trailer");
        };
        if name.trim().is_empty() {
            bail!("malformed HTTP chunked trailer");
        }
    }
}

async fn read_chunked_body_streaming<R, F>(
    reader: &mut R,
    status: u16,
    on_chunk: &mut F,
) -> Result<()>
where
    R: AsyncBufRead + Unpin,
    F: FnMut(u16, &[u8]) -> Result<()>,
{
    let mut line_buf = Vec::new();
    loop {
        let Some(_) = read_crlf_line_bounded(
            reader,
            MAX_CHUNK_LINE_BYTES,
            &mut line_buf,
            "HTTP chunk size line",
        )
        .await?
        else {
            bail!("unterminated HTTP chunked body");
        };
        let chunk_len = parse_chunk_size(&line_buf)?;
        if chunk_len == 0 {
            return read_chunked_trailers(reader, MAX_HTTP_HEADER_BYTES).await;
        }

        let mut remaining = chunk_len;
        while remaining > 0 {
            let avail = reader.fill_buf().await?;
            if avail.is_empty() {
                bail!("truncated HTTP chunked body");
            }
            let take = avail.len().min(remaining);
            on_chunk(status, &avail[..take])?;
            reader.consume(take);
            remaining -= take;
        }

        let mut crlf = [0u8; 2];
        match reader.read_exact(&mut crlf).await {
            Ok(_) => {}
            Err(err) if err.kind() == std::io::ErrorKind::UnexpectedEof => {
                bail!("truncated HTTP chunked body");
            }
            Err(err) => return Err(err.into()),
        }
        if &crlf != b"\r\n" {
            bail!("malformed HTTP chunk terminator");
        }
    }
}

/// Parses an HTTP/1.1 response in a single pass and streams decoded body bytes to `on_chunk`,
/// supporting leading `1xx` interim blocks, `HEAD`/`204`/`304`, `Transfer-Encoding: chunked`,
/// `Content-Length`, and EOF-terminated bodies.
pub(crate) async fn read_http_response_streaming<R, F>(
    reader: &mut R,
    method: &str,
    mut on_chunk: F,
) -> Result<u16>
where
    R: AsyncBufRead + Unpin,
    F: FnMut(u16, &[u8]) -> Result<()>,
{
    let head = read_http_response_head(reader, MAX_HTTP_HEADER_BYTES).await?;
    if method.eq_ignore_ascii_case("HEAD") || head.status == 204 || head.status == 304 {
        return Ok(head.status);
    }

    if head.is_chunked {
        read_chunked_body_streaming(reader, head.status, &mut on_chunk).await?;
        return Ok(head.status);
    }

    if let Some(expected) = head.content_length {
        let mut remaining = expected;
        let mut received = 0usize;
        while remaining > 0 {
            let avail = reader.fill_buf().await?;
            if avail.is_empty() {
                bail!(
                    "truncated HTTP response body from Docker Engine: expected {} bytes, got {}",
                    expected,
                    received
                );
            }
            let take = avail.len().min(remaining);
            on_chunk(head.status, &avail[..take])?;
            reader.consume(take);
            remaining -= take;
            received += take;
        }
        return Ok(head.status);
    }

    loop {
        let avail = reader.fill_buf().await?;
        if avail.is_empty() {
            break;
        }
        let len = avail.len();
        on_chunk(head.status, avail)?;
        reader.consume(len);
    }
    Ok(head.status)
}

pub(super) struct PullNdjsonScanner {
    line_buf: Vec<u8>,
    max_line_bytes: usize,
}

impl PullNdjsonScanner {
    pub(super) fn new(max_line_bytes: usize) -> Self {
        Self {
            line_buf: Vec::new(),
            max_line_bytes,
        }
    }

    fn check_line(raw_line: &[u8], image_ref: &str) -> Result<()> {
        let trimmed = raw_line.strip_suffix(b"\r").unwrap_or(raw_line);
        if trimmed.is_empty() {
            return Ok(());
        }
        if let Ok(v) = serde_json::from_slice::<Value>(trimmed) {
            if let Some(err) = v.get("error").and_then(Value::as_str) {
                bail!("拉取镜像 {} 失败: {}", image_ref, err);
            }
        }
        Ok(())
    }

    pub(super) fn push(&mut self, chunk: &[u8], image_ref: &str) -> Result<()> {
        let mut rest = chunk;
        while let Some(nl) = rest.iter().position(|&b| b == b'\n') {
            let part = &rest[..nl];
            if self.line_buf.is_empty() {
                if part.len() > self.max_line_bytes {
                    bail!(
                        "拉取镜像 {} 失败: Docker Engine 返回的单行进度超过 {} 字节限制",
                        image_ref,
                        self.max_line_bytes
                    );
                }
                Self::check_line(part, image_ref)?;
            } else {
                let next_len = self
                    .line_buf
                    .len()
                    .checked_add(part.len())
                    .ok_or_else(|| anyhow!("拉取镜像 {} 失败: 响应行长度溢出", image_ref))?;
                if next_len > self.max_line_bytes {
                    bail!(
                        "拉取镜像 {} 失败: Docker Engine 返回的单行进度超过 {} 字节限制",
                        image_ref,
                        self.max_line_bytes
                    );
                }
                self.line_buf.extend_from_slice(part);
                Self::check_line(&self.line_buf, image_ref)?;
                self.line_buf.clear();
            }
            rest = &rest[nl + 1..];
        }

        if !rest.is_empty() {
            let next_len = self
                .line_buf
                .len()
                .checked_add(rest.len())
                .ok_or_else(|| anyhow!("拉取镜像 {} 失败: 响应行长度溢出", image_ref))?;
            if next_len > self.max_line_bytes {
                bail!(
                    "拉取镜像 {} 失败: Docker Engine 返回的单行进度超过 {} 字节限制",
                    image_ref,
                    self.max_line_bytes
                );
            }
            self.line_buf.extend_from_slice(rest);
        }
        Ok(())
    }

    pub(super) fn finish(&mut self, image_ref: &str) -> Result<()> {
        if !self.line_buf.is_empty() {
            Self::check_line(&self.line_buf, image_ref)?;
            self.line_buf.clear();
        }
        Ok(())
    }
}

#[cfg(test)]
pub(crate) fn parse_http_response(method: &str, raw: &[u8]) -> Result<(u16, Vec<u8>)> {
    let mut cursor = std::io::Cursor::new(raw);
    let mut body = Vec::new();
    let status = futures::executor::block_on(read_http_response_streaming(
        &mut cursor,
        method,
        |_status, chunk| {
            body.extend_from_slice(chunk);
            Ok(())
        },
    ))?;
    Ok((status, body))
}

#[cfg(test)]
mod http_framing_tests {
    use super::*;
    use std::pin::Pin;
    use std::task::{Context as TaskContext, Poll};
    use tokio::io::{AsyncRead, BufReader, ReadBuf};

    struct PendingAfterSlice<'a> {
        data: &'a [u8],
        pos: usize,
        max_chunk: usize,
    }

    impl<'a> PendingAfterSlice<'a> {
        fn new(data: &'a [u8], max_chunk: usize) -> Self {
            Self {
                data,
                pos: 0,
                max_chunk: max_chunk.max(1),
            }
        }
    }

    impl AsyncRead for PendingAfterSlice<'_> {
        fn poll_read(
            mut self: Pin<&mut Self>,
            _cx: &mut TaskContext<'_>,
            buf: &mut ReadBuf<'_>,
        ) -> Poll<std::io::Result<()>> {
            if self.pos >= self.data.len() {
                return Poll::Pending;
            }
            let remaining = self.data.len() - self.pos;
            let take = remaining.min(self.max_chunk).min(buf.remaining());
            buf.put_slice(&self.data[self.pos..self.pos + take]);
            self.pos += take;
            Poll::Ready(Ok(()))
        }
    }

    async fn read_streaming_without_eof(
        method: &str,
        raw: &[u8],
        max_chunk: usize,
    ) -> Result<(u16, Vec<u8>)> {
        let mut reader = BufReader::new(PendingAfterSlice::new(raw, max_chunk));
        let mut body = Vec::new();
        let status = read_http_response_streaming(&mut reader, method, |_status, chunk| {
            body.extend_from_slice(chunk);
            Ok(())
        })
        .await?;
        Ok((status, body))
    }

    #[tokio::test]
    async fn test_streaming_reader_completes_without_eof() {
        let complete = b"HTTP/1.1 201 Created\r\nContent-Length: 10\r\n\r\n{\"Id\":\"1\"}";
        let (st, body) = read_streaming_without_eof("POST", complete, 3)
            .await
            .expect("Content-Length response should finish without EOF");
        assert_eq!(st, 201);
        assert_eq!(body, b"{\"Id\":\"1\"}");

        let no_content = b"HTTP/1.1 204 No Content\r\n\r\n";
        let (st, body) = read_streaming_without_eof("POST", no_content, 1)
            .await
            .expect("204 response should finish without EOF");
        assert_eq!(st, 204);
        assert!(body.is_empty());

        let not_modified = b"HTTP/1.1 304 Not Modified\r\n\r\n";
        let (st, body) = read_streaming_without_eof("POST", not_modified, 1)
            .await
            .expect("304 response should finish without EOF");
        assert_eq!(st, 304);
        assert!(body.is_empty());

        let head_resp = b"HTTP/1.1 200 OK\r\nContent-Length: 1024\r\n\r\n";
        let (st, body) = read_streaming_without_eof("HEAD", head_resp, 2)
            .await
            .expect("HEAD response should finish without EOF");
        assert_eq!(st, 200);
        assert!(body.is_empty());

        let chunked_done =
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n2\r\nok\r\n0\r\n\r\n";
        let (st, body) = read_streaming_without_eof("GET", chunked_done, 1)
            .await
            .expect("chunked response should finish without EOF");
        assert_eq!(st, 200);
        assert_eq!(body, b"ok");

        let chunked_with_trailers = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n2\r\nok\r\n0\r\nX-Trailer: done\r\n\r\n";
        let (st, body) = read_streaming_without_eof("GET", chunked_with_trailers, 2)
            .await
            .expect("chunked response with trailers should finish without EOF");
        assert_eq!(st, 200);
        assert_eq!(body, b"ok");
    }

    #[test]
    fn test_chunked_overflow_and_malformed_hex_rejected() {
        let wrap = |chunked_body: &[u8]| {
            let mut raw = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n".to_vec();
            raw.extend_from_slice(chunked_body);
            raw
        };

        let huge_hex = wrap(b"ffffffffffffffffffffffff\r\nabc\r\n0\r\n\r\n");
        assert!(parse_http_response("GET", &huge_hex).is_err());

        let usize_max_hex = wrap(format!("{:x}\r\nabc\r\n0\r\n\r\n", usize::MAX).as_bytes());
        assert!(parse_http_response("GET", &usize_max_hex).is_err());

        let malformed_hex = wrap(b"zz\r\nok\r\n0\r\n\r\n");
        assert!(parse_http_response("GET", &malformed_hex).is_err());

        let signed_hex = wrap(b"+2\r\nok\r\n0\r\n\r\n");
        assert!(parse_http_response("GET", &signed_hex).is_err());

        let bad_chunk_terminator = wrap(b"2\r\nokXX0\r\n\r\n");
        assert!(parse_http_response("GET", &bad_chunk_terminator).is_err());

        let unterminated = wrap(b"2\r\nok\r\n");
        assert!(parse_http_response("GET", &unterminated).is_err());
    }

    #[test]
    fn test_chunked_extensions_and_trailers() {
        let wrap = |chunked_body: &[u8]| {
            let mut raw = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n".to_vec();
            raw.extend_from_slice(chunked_body);
            raw
        };

        let with_ext =
            wrap(b"5;ext=foo;bar=1\r\nhello\r\n6;next\r\n world\r\n0;final=true\r\n\r\n");
        let (st, body) = parse_http_response("GET", &with_ext).unwrap();
        assert_eq!(st, 200);
        assert_eq!(body, b"hello world");

        let with_trailers =
            wrap(b"2\r\nok\r\n0\r\nX-Docker-Checksum: sha256:abc\r\nX-Extra: 1\r\n\r\n");
        let (st, body) = parse_http_response("GET", &with_trailers).unwrap();
        assert_eq!(st, 200);
        assert_eq!(body, b"ok");

        let incomplete_trailers = wrap(b"2\r\nok\r\n0\r\nX-Docker-Checksum: sha256:abc\r\n");
        assert!(parse_http_response("GET", &incomplete_trailers).is_err());

        let invalid_trailers = wrap(b"2\r\nok\r\n0\r\nmalformed-trailer-line\r\n\r\n");
        assert!(parse_http_response("GET", &invalid_trailers).is_err());
    }

    #[test]
    fn test_interim_1xx_and_head_and_content_length_and_eof_body() {
        let interim_only = b"HTTP/1.1 100 Continue\r\n\r\n";
        assert!(parse_http_response("POST", interim_only).is_err());

        let interim_then_ok =
            b"HTTP/1.1 100 Continue\r\n\r\nHTTP/1.1 102 Processing\r\n\r\nHTTP/1.1 200 OK\r\nContent-Length: 4\r\n\r\ndone";
        let (status, body) = parse_http_response("POST", interim_then_ok).unwrap();
        assert_eq!(status, 200);
        assert_eq!(body, b"done");

        let head_resp = b"HTTP/1.1 200 OK\r\nContent-Length: 1024\r\n\r\n";
        let (head_status, head_body) = parse_http_response("HEAD", head_resp).unwrap();
        assert_eq!(head_status, 200);
        assert!(head_body.is_empty());

        let trailing_bytes = b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\nhelloEXTRA_GARBAGE";
        let (st, truncated_body) = parse_http_response("GET", trailing_bytes).unwrap();
        assert_eq!(st, 200);
        assert_eq!(truncated_body, b"hello");

        let short_body = b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\n\r\nshort";
        assert!(parse_http_response("GET", short_body).is_err());

        let eof_body = b"HTTP/1.1 200 OK\r\nConnection: close\r\n\r\nstream-until-eof";
        let (st, body) = parse_http_response("GET", eof_body).unwrap();
        assert_eq!(st, 200);
        assert_eq!(body, b"stream-until-eof");
    }

    #[tokio::test]
    async fn test_malformed_headers_and_size_caps() {
        let cases: &[&[u8]] = &[
            b"",
            b"INVALID 200 OK\r\n\r\n",
            b"HTTP/1.1 abc OK\r\n\r\n",
            b"HTTP/1.1 200 OK\nContent-Length: 0\n\n",
            b"HTTP/1.1 200 OK\r\nMalformedHeaderWithoutColon\r\n\r\n",
            b"HTTP/1.1 200 OK\r\n: empty-name\r\n\r\n",
            b"HTTP/1.1 200 OK\r\nContent-Length: -1\r\n\r\n",
            b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nContent-Length: 4\r\n\r\nabcd",
        ];
        for raw in cases {
            assert!(
                parse_http_response("GET", raw).is_err(),
                "expected malformed response to fail: {:?}",
                String::from_utf8_lossy(raw)
            );
        }

        // Oversized header block must fail against MAX_HTTP_HEADER_BYTES.
        let mut huge_headers = b"HTTP/1.1 200 OK\r\n".to_vec();
        let line = format!("X-Pad: {}\r\n", "a".repeat(1000));
        while huge_headers.len() <= MAX_HTTP_HEADER_BYTES + 1024 {
            huge_headers.extend_from_slice(line.as_bytes());
        }
        huge_headers.extend_from_slice(b"\r\n");
        let err = parse_http_response("GET", &huge_headers)
            .expect_err("headers exceeding 64 KiB cap must fail");
        assert!(err.to_string().contains("maximum size limit"));

        // Oversized chunked trailers must also fail against MAX_HTTP_HEADER_BYTES.
        let mut huge_trailers =
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n0\r\n".to_vec();
        while huge_trailers.len() <= MAX_HTTP_HEADER_BYTES + 2048 {
            huge_trailers.extend_from_slice(line.as_bytes());
        }
        huge_trailers.extend_from_slice(b"\r\n");
        let err = parse_http_response("GET", &huge_trailers)
            .expect_err("trailers exceeding 64 KiB cap must fail");
        assert!(err.to_string().contains("maximum size limit"));

        // Sink callback can enforce an incremental body cap without reading the full stream.
        let body_stream = b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\n\r\n";
        let mut raw = body_stream.to_vec();
        raw.extend_from_slice(&[b'x'; 100]);
        let mut cursor = std::io::Cursor::new(raw);
        let mut seen = 0usize;
        let err = read_http_response_streaming(&mut cursor, "GET", |_st, chunk| {
            seen += chunk.len();
            if seen > 32 {
                bail!("sink cap exceeded");
            }
            Ok(())
        })
        .await
        .expect_err("sink cap should abort streaming");
        assert!(err.to_string().contains("sink cap exceeded"));
    }

    #[test]
    fn test_pull_ndjson_scanner_split_lines_final_line_and_caps() {
        let mut scanner = PullNdjsonScanner::new(128);
        scanner
            .push(b"{\"status\":\"Pulling\"}\r\n{\"stat", "repo:tag")
            .unwrap();
        scanner
            .push(b"us\":\"Downloading\"}\n{\"status\":\"Done\"}", "repo:tag")
            .unwrap();
        scanner.finish("repo:tag").unwrap();

        let mut split_err = PullNdjsonScanner::new(128);
        split_err
            .push(b"{\"status\":\"ok\"}\n{\"err", "repo:tag")
            .unwrap();
        let err = split_err
            .push(b"or\":\"unauthorized\"}\n", "repo:tag")
            .expect_err("split error line must fail");
        assert!(err.to_string().contains("unauthorized"));

        let mut final_err = PullNdjsonScanner::new(128);
        final_err
            .push(b"{\"error\":\"manifest unknown\"}", "repo:tag")
            .unwrap();
        let err = final_err
            .finish("repo:tag")
            .expect_err("final line without newline containing error must fail");
        assert!(err.to_string().contains("manifest unknown"));

        let mut capped = PullNdjsonScanner::new(16);
        let err = capped
            .push(b"{\"status\":\"this line exceeds 16 bytes\"}", "repo:tag")
            .expect_err("oversized NDJSON line must fail");
        assert!(err.to_string().contains("16 字节限制"));
    }
}
