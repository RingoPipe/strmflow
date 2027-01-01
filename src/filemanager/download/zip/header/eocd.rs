use super::format::{
    checked_u16, checked_u32, EOCD_SIG, ZIP64_EOCD_LOCATOR_SIG, ZIP64_EOCD_SIG, ZIP_VERSION_45,
};
use std::io::Write;

pub(super) fn write_zip64_eocd<W: Write>(
    w: &mut W,
    entry_count: usize,
    cd_size: u64,
    cd_offset: u64,
) -> std::io::Result<()> {
    let zip64_eocd_offset = cd_offset.checked_add(cd_size).ok_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "ZIP64 EOCD offset overflow",
        )
    })?;
    let entry_count_u64 = entry_count as u64;
    w.write_all(&ZIP64_EOCD_SIG.to_le_bytes())?;
    w.write_all(&44u64.to_le_bytes())?;
    w.write_all(&ZIP_VERSION_45.to_le_bytes())?;
    w.write_all(&ZIP_VERSION_45.to_le_bytes())?;
    w.write_all(&0u32.to_le_bytes())?;
    w.write_all(&0u32.to_le_bytes())?;
    w.write_all(&entry_count_u64.to_le_bytes())?;
    w.write_all(&entry_count_u64.to_le_bytes())?;
    w.write_all(&cd_size.to_le_bytes())?;
    w.write_all(&cd_offset.to_le_bytes())?;

    w.write_all(&ZIP64_EOCD_LOCATOR_SIG.to_le_bytes())?;
    w.write_all(&0u32.to_le_bytes())?;
    w.write_all(&zip64_eocd_offset.to_le_bytes())?;
    w.write_all(&1u32.to_le_bytes())?;

    let count_u16 = entry_count.min(u16::MAX as usize) as u16;
    w.write_all(&EOCD_SIG.to_le_bytes())?;
    w.write_all(&0u16.to_le_bytes())?;
    w.write_all(&0u16.to_le_bytes())?;
    w.write_all(&count_u16.to_le_bytes())?;
    w.write_all(&count_u16.to_le_bytes())?;
    w.write_all(&u32::MAX.to_le_bytes())?;
    w.write_all(&u32::MAX.to_le_bytes())?;
    w.write_all(&0u16.to_le_bytes())?;
    Ok(())
}

pub(super) fn write_zip32_eocd<W: Write>(
    w: &mut W,
    entry_count: usize,
    cd_size: u64,
    cd_offset: u64,
) -> std::io::Result<()> {
    let count_u16 = checked_u16(entry_count, "ZIP32 entry count overflow")?;
    let cd_size_u32 = checked_u32(cd_size, "ZIP32 central directory size overflow")?;
    let cd_offset_u32 = checked_u32(cd_offset, "ZIP32 central directory offset overflow")?;
    w.write_all(&EOCD_SIG.to_le_bytes())?;
    w.write_all(&0u16.to_le_bytes())?;
    w.write_all(&0u16.to_le_bytes())?;
    w.write_all(&count_u16.to_le_bytes())?;
    w.write_all(&count_u16.to_le_bytes())?;
    w.write_all(&cd_size_u32.to_le_bytes())?;
    w.write_all(&cd_offset_u32.to_le_bytes())?;
    w.write_all(&0u16.to_le_bytes())?;
    Ok(())
}
