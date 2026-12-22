use anyhow::{anyhow, bail, Context, Result};
use tokio::io::{AsyncBufRead, AsyncBufReadExt};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct ParsedResponseHead {
    pub(super) status: u16,
    pub(super) content_length: Option<usize>,
    pub(super) is_chunked: bool,
}

pub(super) async fn read_crlf_line_bounded<R: AsyncBufRead + Unpin>(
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

pub(super) async fn read_http_response_head<R: AsyncBufRead + Unpin>(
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
