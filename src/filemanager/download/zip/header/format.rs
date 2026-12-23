use std::io::Write;

pub(super) const LOCAL_FILE_HEADER_SIG: u32 = 0x0403_4b50;
pub(super) const DATA_DESCRIPTOR_SIG: u32 = 0x0807_4b50;
pub(super) const CENTRAL_DIR_ENTRY_SIG: u32 = 0x0201_4b50;
pub(super) const ZIP64_EOCD_SIG: u32 = 0x0606_4b50;
pub(super) const ZIP64_EOCD_LOCATOR_SIG: u32 = 0x0706_4b50;
pub(super) const EOCD_SIG: u32 = 0x0605_4b50;
pub(super) const ZIP64_EXTRA_HEADER_ID: u16 = 0x0001;

pub(super) const ZIP_VERSION_20: u16 = 20;
pub(super) const ZIP_VERSION_45: u16 = 45;
pub(super) const ZIP_STREAMING_UTF8_FLAGS: u16 = (1 << 3) | (1 << 11);

// Fixed DOS timestamp (2022-01-01 00:00:00) for deterministic streaming archive headers.
pub(super) const DEFAULT_DOS_TIME: u16 = 0;
pub(super) const DEFAULT_DOS_DATE: u16 = 0x5421;

pub(super) fn zip_version_needed(use_zip64: bool) -> u16 {
    if use_zip64 {
        ZIP_VERSION_45
    } else {
        ZIP_VERSION_20
    }
}

pub(super) fn write_dos_timestamp<W: Write>(w: &mut W) -> std::io::Result<()> {
    w.write_all(&DEFAULT_DOS_TIME.to_le_bytes())?;
    w.write_all(&DEFAULT_DOS_DATE.to_le_bytes())?;
    Ok(())
}

pub(super) fn checked_u16(val: usize, err_msg: &'static str) -> std::io::Result<u16> {
    u16::try_from(val).map_err(|_| std::io::Error::new(std::io::ErrorKind::InvalidData, err_msg))
}

pub(super) fn checked_u32(val: u64, err_msg: &'static str) -> std::io::Result<u32> {
    u32::try_from(val).map_err(|_| std::io::Error::new(std::io::ErrorKind::InvalidData, err_msg))
}
