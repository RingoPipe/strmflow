use super::eocd::{write_zip32_eocd, write_zip64_eocd};
use super::format::{
    checked_u16, checked_u32, write_dos_timestamp, zip_version_needed, CENTRAL_DIR_ENTRY_SIG,
    ZIP64_EXTRA_HEADER_ID, ZIP_STREAMING_UTF8_FLAGS,
};
use super::ZipCentralEntry;
use std::io::Write;

fn write_central_directory_entry<W: Write>(
    w: &mut W,
    e: &ZipCentralEntry,
    version: u16,
    flags: u16,
    use_zip64: bool,
) -> std::io::Result<u64> {
    let extra_len: u16 = if use_zip64 { 28 } else { 0 };
    let comp_u32 = if use_zip64 {
        u32::MAX
    } else {
        checked_u32(e.comp_size, "ZIP32 central directory comp_size overflow")?
    };
    let uncomp_u32 = if use_zip64 {
        u32::MAX
    } else {
        checked_u32(
            e.uncomp_size,
            "ZIP32 central directory uncomp_size overflow",
        )?
    };
    let offset_u32 = if use_zip64 {
        u32::MAX
    } else {
        checked_u32(
            e.local_header_offset,
            "ZIP32 central directory local_header_offset overflow",
        )?
    };
    let name_len = checked_u16(
        e.name.len(),
        "ZIP central directory entry path exceeds 65535 bytes",
    )?;
    w.write_all(&CENTRAL_DIR_ENTRY_SIG.to_le_bytes())?;
    w.write_all(&version.to_le_bytes())?;
    w.write_all(&version.to_le_bytes())?;
    w.write_all(&flags.to_le_bytes())?;
    w.write_all(&e.method.to_le_bytes())?;
    write_dos_timestamp(w)?;
    w.write_all(&e.crc32.to_le_bytes())?;
    w.write_all(&comp_u32.to_le_bytes())?;
    w.write_all(&uncomp_u32.to_le_bytes())?;
    w.write_all(&name_len.to_le_bytes())?;
    w.write_all(&extra_len.to_le_bytes())?;
    w.write_all(&0u16.to_le_bytes())?;
    w.write_all(&0u16.to_le_bytes())?;
    w.write_all(&0u16.to_le_bytes())?;
    w.write_all(&0u32.to_le_bytes())?;
    w.write_all(&offset_u32.to_le_bytes())?;
    w.write_all(&e.name)?;
    if use_zip64 {
        w.write_all(&ZIP64_EXTRA_HEADER_ID.to_le_bytes())?;
        w.write_all(&24u16.to_le_bytes())?;
        w.write_all(&e.uncomp_size.to_le_bytes())?;
        w.write_all(&e.comp_size.to_le_bytes())?;
        w.write_all(&e.local_header_offset.to_le_bytes())?;
    }
    Ok(46 + e.name.len() as u64 + extra_len as u64)
}

pub(in crate::filemanager::download) fn write_zip_central_directory<W: Write>(
    w: &mut W,
    entries: &[ZipCentralEntry],
    cd_offset: u64,
    use_zip64: bool,
) -> std::io::Result<()> {
    let mut cd_size: u64 = 0;
    let version = zip_version_needed(use_zip64);
    for e in entries {
        let entry_size =
            write_central_directory_entry(w, e, version, ZIP_STREAMING_UTF8_FLAGS, use_zip64)?;
        cd_size = cd_size.checked_add(entry_size).ok_or_else(|| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "ZIP central directory size overflow",
            )
        })?;
    }

    if use_zip64 {
        write_zip64_eocd(w, entries.len(), cd_size, cd_offset)
    } else {
        write_zip32_eocd(w, entries.len(), cd_size, cd_offset)
    }
}
