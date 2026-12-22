use super::head::read_crlf_line_bounded;
use super::MAX_HTTP_HEADER_BYTES;
use anyhow::{bail, Context, Result};
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncReadExt};

const MAX_CHUNK_LINE_BYTES: usize = 8 * 1024;

fn parse_chunk_size(line: &[u8]) -> Result<usize> {
    let text = std::str::from_utf8(line).context("invalid UTF-8 in HTTP chunk size")?;
    let size_token = text.split(';').next().unwrap_or("").trim();
    if size_token.is_empty() || !size_token.bytes().all(|b| b.is_ascii_hexdigit()) {
        bail!("invalid hex chunk size '{}'", size_token);
    }
    usize::from_str_radix(size_token, 16)
        .with_context(|| format!("invalid hex chunk size '{}'", size_token))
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

pub(super) async fn read_chunked_body_streaming<R, F>(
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
