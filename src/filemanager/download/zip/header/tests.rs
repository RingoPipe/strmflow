use super::format::{
    CENTRAL_DIR_ENTRY_SIG, DATA_DESCRIPTOR_SIG, DEFAULT_DOS_DATE, DEFAULT_DOS_TIME, EOCD_SIG,
    LOCAL_FILE_HEADER_SIG, ZIP64_EOCD_LOCATOR_SIG, ZIP64_EOCD_SIG, ZIP64_EXTRA_HEADER_ID,
};
use super::{
    write_zip_central_directory, write_zip_data_descriptor, write_zip_local_header, ZipCentralEntry,
};
use std::io::ErrorKind;

#[test]
fn test_local_header_zip32_and_zip64_layout() {
    let name = b"dir/demo.strm";

    let mut zip32 = Vec::new();
    write_zip_local_header(&mut zip32, name, 0, false).unwrap();
    assert_eq!(zip32.len(), 30 + name.len());
    assert_eq!(&zip32[0..4], &LOCAL_FILE_HEADER_SIG.to_le_bytes());
    assert_eq!(&zip32[4..6], &20u16.to_le_bytes());
    assert_eq!(&zip32[10..12], &DEFAULT_DOS_TIME.to_le_bytes());
    assert_eq!(&zip32[12..14], &DEFAULT_DOS_DATE.to_le_bytes());
    assert_eq!(&zip32[28..30], &0u16.to_le_bytes());
    assert_eq!(&zip32[30..], name);

    let mut zip64 = Vec::new();
    write_zip_local_header(&mut zip64, name, 8, true).unwrap();
    assert_eq!(zip64.len(), 30 + name.len() + 20);
    assert_eq!(&zip64[4..6], &45u16.to_le_bytes());
    assert_eq!(&zip64[28..30], &20u16.to_le_bytes());
    let extra_start = 30 + name.len();
    assert_eq!(
        &zip64[extra_start..extra_start + 2],
        &ZIP64_EXTRA_HEADER_ID.to_le_bytes()
    );
    assert_eq!(
        &zip64[extra_start + 2..extra_start + 4],
        &16u16.to_le_bytes()
    );
}

#[test]
fn test_data_descriptor_and_overflow_validation() {
    let mut desc32 = Vec::new();
    write_zip_data_descriptor(&mut desc32, 0x1234_5678, 100, 200, false).unwrap();
    assert_eq!(desc32.len(), 16);
    assert_eq!(&desc32[0..4], &DATA_DESCRIPTOR_SIG.to_le_bytes());
    assert_eq!(&desc32[4..8], &0x1234_5678u32.to_le_bytes());

    let mut desc64 = Vec::new();
    let over_4gib = u64::from(u32::MAX) + 1;
    write_zip_data_descriptor(&mut desc64, 0x1234_5678, over_4gib, over_4gib, true).unwrap();
    assert_eq!(desc64.len(), 24);
    assert_eq!(&desc64[8..16], &over_4gib.to_le_bytes());
    assert_eq!(&desc64[16..24], &over_4gib.to_le_bytes());

    let mut overflow_buf = Vec::new();
    let err = write_zip_data_descriptor(&mut overflow_buf, 0, over_4gib, 1, false).unwrap_err();
    assert_eq!(err.kind(), ErrorKind::InvalidData);

    let too_long = vec![b'a'; usize::from(u16::MAX) + 1];
    let mut name_buf = Vec::new();
    let name_err = write_zip_local_header(&mut name_buf, &too_long, 0, false).unwrap_err();
    assert_eq!(name_err.kind(), ErrorKind::InvalidData);
}

#[test]
fn test_central_directory_zip64_records_and_zip32_overflow_checks() {
    let over_4gib = u64::from(u32::MAX) + 16;
    let entry = ZipCentralEntry {
        name: b"big.bin".to_vec(),
        method: 0,
        crc32: 0xdead_beef,
        comp_size: over_4gib,
        uncomp_size: over_4gib,
        local_header_offset: over_4gib,
    };

    let mut zip64_cd = Vec::new();
    write_zip_central_directory(&mut zip64_cd, std::slice::from_ref(&entry), over_4gib, true)
        .unwrap();
    assert_eq!(&zip64_cd[0..4], &CENTRAL_DIR_ENTRY_SIG.to_le_bytes());
    assert!(zip64_cd
        .windows(4)
        .any(|w| w == ZIP64_EOCD_SIG.to_le_bytes()));
    assert!(zip64_cd
        .windows(4)
        .any(|w| w == ZIP64_EOCD_LOCATOR_SIG.to_le_bytes()));
    assert!(zip64_cd.windows(4).any(|w| w == EOCD_SIG.to_le_bytes()));

    let mut zip32_cd = Vec::new();
    let err = write_zip_central_directory(&mut zip32_cd, &[entry], 0, false).unwrap_err();
    assert_eq!(err.kind(), ErrorKind::InvalidData);
}
