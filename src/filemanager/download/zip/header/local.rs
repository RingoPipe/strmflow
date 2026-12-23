use super::format::{
    checked_u16, checked_u32, write_dos_timestamp, zip_version_needed, DATA_DESCRIPTOR_SIG,
    LOCAL_FILE_HEADER_SIG, ZIP64_EXTRA_HEADER_ID, ZIP_STREAMING_UTF8_FLAGS,
};
use std::io::Write;

pub(in crate::filemanager::download) fn write_zip_local_header<W: Write>(
    w: &mut W,
    name: &[u8],
    method: u16,
    use_zip64: bool,
) -> std::io::Result<()> {
    let version_needed = zip_version_needed(use_zip64);
    let extra_len: u16 = if use_zip64 { 20 } else { 0 };
    w.write_all(&LOCAL_FILE_HEADER_SIG.to_le_bytes())?;
    w.write_all(&version_needed.to_le_bytes())?;
    w.write_all(&ZIP_STREAMING_UTF8_FLAGS.to_le_bytes())?;
    w.write_all(&method.to_le_bytes())?;
    write_dos_timestamp(w)?;
    w.write_all(&0u32.to_le_bytes())?;
    w.write_all(&0u32.to_le_bytes())?;
    w.write_all(&0u32.to_le_bytes())?;
    let name_len = checked_u16(name.len(), "ZIP entry path exceeds 65535 bytes")?;
    w.write_all(&name_len.to_le_bytes())?;
    w.write_all(&extra_len.to_le_bytes())?;
    w.write_all(name)?;
    if use_zip64 {
        w.write_all(&ZIP64_EXTRA_HEADER_ID.to_le_bytes())?;
        w.write_all(&16u16.to_le_bytes())?;
        w.write_all(&0u64.to_le_bytes())?;
        w.write_all(&0u64.to_le_bytes())?;
    }
    Ok(())
}

pub(in crate::filemanager::download) fn write_zip_data_descriptor<W: Write>(
    w: &mut W,
    crc32: u32,
    comp_size: u64,
    uncomp_size: u64,
    use_zip64: bool,
) -> std::io::Result<()> {
    w.write_all(&DATA_DESCRIPTOR_SIG.to_le_bytes())?;
    w.write_all(&crc32.to_le_bytes())?;
    if use_zip64 {
        w.write_all(&comp_size.to_le_bytes())?;
        w.write_all(&uncomp_size.to_le_bytes())?;
    } else {
        let comp_u32 = checked_u32(comp_size, "ZIP32 compressed entry exceeded 4 GiB")?;
        let uncomp_u32 = checked_u32(uncomp_size, "ZIP32 uncompressed entry exceeded 4 GiB")?;
        w.write_all(&comp_u32.to_le_bytes())?;
        w.write_all(&uncomp_u32.to_le_bytes())?;
    }
    Ok(())
}
