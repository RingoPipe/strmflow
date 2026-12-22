use super::chunked::read_chunked_body_streaming;
use super::head::read_http_response_head;
use super::MAX_HTTP_HEADER_BYTES;
use anyhow::{bail, Result};
use tokio::io::{AsyncBufRead, AsyncBufReadExt};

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
