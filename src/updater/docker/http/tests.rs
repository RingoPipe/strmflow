use super::*;
use anyhow::{bail, Result};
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

    let chunked_done = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n2\r\nok\r\n0\r\n\r\n";
    let (st, body) = read_streaming_without_eof("GET", chunked_done, 1)
        .await
        .expect("chunked response should finish without EOF");
    assert_eq!(st, 200);
    assert_eq!(body, b"ok");

    let chunked_with_trailers =
        b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n2\r\nok\r\n0\r\nX-Trailer: done\r\n\r\n";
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

    let with_ext = wrap(b"5;ext=foo;bar=1\r\nhello\r\n6;next\r\n world\r\n0;final=true\r\n\r\n");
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
    let mut huge_trailers = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n0\r\n".to_vec();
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
