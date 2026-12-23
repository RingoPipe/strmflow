use std::io::Write;

pub(in crate::filemanager::download) struct ZipCentralEntry {
    pub(in crate::filemanager::download) name: Vec<u8>,
    pub(in crate::filemanager::download) method: u16,
    pub(in crate::filemanager::download) crc32: u32,
    pub(in crate::filemanager::download) comp_size: u64,
    pub(in crate::filemanager::download) uncomp_size: u64,
    pub(in crate::filemanager::download) local_header_offset: u64,
}

pub(in crate::filemanager::download) fn write_zip_local_header<W: Write>(
    w: &mut W,
    name: &[u8],
    method: u16,
    use_zip64: bool,
) -> std::io::Result<()> {
    let flags: u16 = (1 << 3) | (1 << 11);
    let version_needed: u16 = if use_zip64 { 45 } else { 20 };
    let extra_len: u16 = if use_zip64 { 20 } else { 0 };
    w.write_all(&0x0403_4b50u32.to_le_bytes())?;
    w.write_all(&version_needed.to_le_bytes())?;
    w.write_all(&flags.to_le_bytes())?;
    w.write_all(&method.to_le_bytes())?;
    w.write_all(&0u16.to_le_bytes())?;
    w.write_all(&0x5421u16.to_le_bytes())?;
    w.write_all(&0u32.to_le_bytes())?;
    w.write_all(&0u32.to_le_bytes())?;
    w.write_all(&0u32.to_le_bytes())?;
    let name_len = u16::try_from(name.len()).map_err(|_| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "ZIP entry path exceeds 65535 bytes",
        )
    })?;
    w.write_all(&name_len.to_le_bytes())?;
    w.write_all(&extra_len.to_le_bytes())?;
    w.write_all(name)?;
    if use_zip64 {
        w.write_all(&0x0001u16.to_le_bytes())?;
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
    w.write_all(&0x0807_4b50u32.to_le_bytes())?;
    w.write_all(&crc32.to_le_bytes())?;
    if use_zip64 {
        w.write_all(&comp_size.to_le_bytes())?;
        w.write_all(&uncomp_size.to_le_bytes())?;
    } else {
        let comp_u32 = u32::try_from(comp_size).map_err(|_| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "ZIP32 compressed entry exceeded 4 GiB",
            )
        })?;
        let uncomp_u32 = u32::try_from(uncomp_size).map_err(|_| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "ZIP32 uncompressed entry exceeded 4 GiB",
            )
        })?;
        w.write_all(&comp_u32.to_le_bytes())?;
        w.write_all(&uncomp_u32.to_le_bytes())?;
    }
    Ok(())
}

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
        u32::try_from(e.comp_size).map_err(|_| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "ZIP32 central directory comp_size overflow",
            )
        })?
    };
    let uncomp_u32 = if use_zip64 {
        u32::MAX
    } else {
        u32::try_from(e.uncomp_size).map_err(|_| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "ZIP32 central directory uncomp_size overflow",
            )
        })?
    };
    let offset_u32 = if use_zip64 {
        u32::MAX
    } else {
        u32::try_from(e.local_header_offset).map_err(|_| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "ZIP32 central directory local_header_offset overflow",
            )
        })?
    };
    let name_len = u16::try_from(e.name.len()).map_err(|_| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "ZIP central directory entry path exceeds 65535 bytes",
        )
    })?;
    w.write_all(&0x0201_4b50u32.to_le_bytes())?;
    w.write_all(&version.to_le_bytes())?;
    w.write_all(&version.to_le_bytes())?;
    w.write_all(&flags.to_le_bytes())?;
    w.write_all(&e.method.to_le_bytes())?;
    w.write_all(&0u16.to_le_bytes())?;
    w.write_all(&0x5421u16.to_le_bytes())?;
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
        w.write_all(&0x0001u16.to_le_bytes())?;
        w.write_all(&24u16.to_le_bytes())?;
        w.write_all(&e.uncomp_size.to_le_bytes())?;
        w.write_all(&e.comp_size.to_le_bytes())?;
        w.write_all(&e.local_header_offset.to_le_bytes())?;
    }
    Ok(46 + e.name.len() as u64 + extra_len as u64)
}

fn write_zip64_eocd<W: Write>(
    w: &mut W,
    entry_count: usize,
    cd_size: u64,
    cd_offset: u64,
) -> std::io::Result<()> {
    let zip64_eocd_offset = cd_offset.saturating_add(cd_size);
    let entry_count_u64 = entry_count as u64;
    w.write_all(&0x0606_4b50u32.to_le_bytes())?;
    w.write_all(&44u64.to_le_bytes())?;
    w.write_all(&45u16.to_le_bytes())?;
    w.write_all(&45u16.to_le_bytes())?;
    w.write_all(&0u32.to_le_bytes())?;
    w.write_all(&0u32.to_le_bytes())?;
    w.write_all(&entry_count_u64.to_le_bytes())?;
    w.write_all(&entry_count_u64.to_le_bytes())?;
    w.write_all(&cd_size.to_le_bytes())?;
    w.write_all(&cd_offset.to_le_bytes())?;

    w.write_all(&0x0706_4b50u32.to_le_bytes())?;
    w.write_all(&0u32.to_le_bytes())?;
    w.write_all(&zip64_eocd_offset.to_le_bytes())?;
    w.write_all(&1u32.to_le_bytes())?;

    let count_u16 = entry_count.min(u16::MAX as usize) as u16;
    w.write_all(&0x0605_4b50u32.to_le_bytes())?;
    w.write_all(&0u16.to_le_bytes())?;
    w.write_all(&0u16.to_le_bytes())?;
    w.write_all(&count_u16.to_le_bytes())?;
    w.write_all(&count_u16.to_le_bytes())?;
    w.write_all(&u32::MAX.to_le_bytes())?;
    w.write_all(&u32::MAX.to_le_bytes())?;
    w.write_all(&0u16.to_le_bytes())?;
    Ok(())
}

fn write_zip32_eocd<W: Write>(
    w: &mut W,
    entry_count: usize,
    cd_size: u64,
    cd_offset: u64,
) -> std::io::Result<()> {
    let count_u16 = u16::try_from(entry_count).map_err(|_| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "ZIP32 entry count overflow",
        )
    })?;
    let cd_size_u32 = u32::try_from(cd_size).map_err(|_| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "ZIP32 central directory size overflow",
        )
    })?;
    let cd_offset_u32 = u32::try_from(cd_offset).map_err(|_| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "ZIP32 central directory offset overflow",
        )
    })?;
    w.write_all(&0x0605_4b50u32.to_le_bytes())?;
    w.write_all(&0u16.to_le_bytes())?;
    w.write_all(&0u16.to_le_bytes())?;
    w.write_all(&count_u16.to_le_bytes())?;
    w.write_all(&count_u16.to_le_bytes())?;
    w.write_all(&cd_size_u32.to_le_bytes())?;
    w.write_all(&cd_offset_u32.to_le_bytes())?;
    w.write_all(&0u16.to_le_bytes())?;
    Ok(())
}

pub(in crate::filemanager::download) fn write_zip_central_directory<W: Write>(
    w: &mut W,
    entries: &[ZipCentralEntry],
    cd_offset: u64,
    use_zip64: bool,
) -> std::io::Result<()> {
    let mut cd_size: u64 = 0;
    let flags: u16 = (1 << 3) | (1 << 11);
    let version: u16 = if use_zip64 { 45 } else { 20 };
    for e in entries {
        let entry_size = write_central_directory_entry(w, e, version, flags, use_zip64)?;
        cd_size = cd_size.saturating_add(entry_size);
    }

    if use_zip64 {
        write_zip64_eocd(w, entries.len(), cd_size, cd_offset)
    } else {
        write_zip32_eocd(w, entries.len(), cd_size, cd_offset)
    }
}
