use std::io::Write;

fn write_tar_octal(buf: &mut [u8], value: u64) {
    let width = buf.len().saturating_sub(1);
    let formatted = format!("{:0width$o}", value, width = width);
    let bytes = formatted.as_bytes();
    let start = bytes.len().saturating_sub(width);
    buf[..width].copy_from_slice(&bytes[start..]);
    buf[width] = 0;
}

/// Writes a 12-byte TAR size field using octal for <8 GiB and GNU base-256 for >=8 GiB files.
pub(in crate::filemanager::download) fn write_tar_size(buf: &mut [u8], size: u64) {
    if size <= 0o77_777_777_777 {
        write_tar_octal(buf, size);
    } else {
        buf.fill(0);
        buf[0] = 0x80;
        let be = size.to_be_bytes();
        let start = buf.len().saturating_sub(be.len());
        buf[start..].copy_from_slice(&be);
    }
}

fn build_tar_header_block(name_bytes: &[u8], size: u64, typeflag: u8, mtime: u64) -> [u8; 512] {
    let mut hdr = [0u8; 512];
    let copy_len = name_bytes.len().min(100);
    hdr[..copy_len].copy_from_slice(&name_bytes[..copy_len]);
    write_tar_octal(&mut hdr[100..108], 0o644);
    write_tar_octal(&mut hdr[108..116], 0);
    write_tar_octal(&mut hdr[116..124], 0);
    write_tar_size(&mut hdr[124..136], size);
    write_tar_octal(&mut hdr[136..148], mtime);
    hdr[148..156].fill(b' ');
    hdr[156] = typeflag;
    hdr[257..263].copy_from_slice(b"ustar\0");
    hdr[263..265].copy_from_slice(b"00");
    let checksum: u32 = hdr.iter().map(|&b| b as u32).sum();
    let chk_str = format!("{:06o}\0 ", checksum);
    hdr[148..156].copy_from_slice(chk_str.as_bytes());
    hdr
}

static ZERO_TAR_BLOCK: [u8; 512] = [0u8; 512];

pub(super) fn build_tar_entry_header_bytes(path: &str, size: u64, mtime: u64) -> Vec<u8> {
    let path_bytes = path.as_bytes();
    let mut out = Vec::with_capacity(if path_bytes.len() > 100 { 1536 } else { 512 });
    if path_bytes.len() > 100 {
        let long_name_len = path_bytes.len() + 1;
        let long_hdr = build_tar_header_block(b"././@LongLink", long_name_len as u64, b'L', mtime);
        out.extend_from_slice(&long_hdr);
        out.extend_from_slice(path_bytes);
        out.push(0);
        let pad = (512 - (long_name_len % 512)) % 512;
        if pad > 0 {
            out.resize(out.len() + pad, 0);
        }
    }
    let hdr = build_tar_header_block(path_bytes, size, b'0', mtime);
    out.extend_from_slice(&hdr);
    out
}

pub(in crate::filemanager::download) fn write_tar_entry_header<W: Write>(
    w: &mut W,
    path: &str,
    size: u64,
    mtime: u64,
) -> std::io::Result<()> {
    let bytes = build_tar_entry_header_bytes(path, size, mtime);
    w.write_all(&bytes)
}

pub(in crate::filemanager::download) fn write_tar_padding<W: Write>(
    w: &mut W,
    size: u64,
) -> std::io::Result<()> {
    let rem = (size % 512) as usize;
    if rem > 0 {
        w.write_all(&ZERO_TAR_BLOCK[..512 - rem])?;
    }
    Ok(())
}
