use super::eocd::{write_zip32_eocd, write_zip64_eocd};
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

    let mut uncomp_overflow_buf = Vec::new();
    let uncomp_err =
        write_zip_data_descriptor(&mut uncomp_overflow_buf, 0, 1, over_4gib, false).unwrap_err();
    assert_eq!(uncomp_err.kind(), ErrorKind::InvalidData);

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
    // Fixed central directory fields must carry u32::MAX sentinels under ZIP64.
    assert_eq!(&zip64_cd[20..24], &u32::MAX.to_le_bytes());
    assert_eq!(&zip64_cd[24..28], &u32::MAX.to_le_bytes());
    assert_eq!(&zip64_cd[30..32], &28u16.to_le_bytes());
    assert_eq!(&zip64_cd[42..46], &u32::MAX.to_le_bytes());
    let extra_start = 46 + entry.name.len();
    assert_eq!(
        &zip64_cd[extra_start..extra_start + 2],
        &ZIP64_EXTRA_HEADER_ID.to_le_bytes()
    );
    assert_eq!(
        &zip64_cd[extra_start + 2..extra_start + 4],
        &24u16.to_le_bytes()
    );
    assert_eq!(
        &zip64_cd[extra_start + 4..extra_start + 12],
        &over_4gib.to_le_bytes()
    );
    assert_eq!(
        &zip64_cd[extra_start + 12..extra_start + 20],
        &over_4gib.to_le_bytes()
    );
    assert_eq!(
        &zip64_cd[extra_start + 20..extra_start + 28],
        &over_4gib.to_le_bytes()
    );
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

    // Individual ZIP32 central directory field overflows must each return InvalidData.
    let uncomp_overflow = ZipCentralEntry {
        name: b"a.bin".to_vec(),
        method: 0,
        crc32: 0,
        comp_size: 10,
        uncomp_size: over_4gib,
        local_header_offset: 0,
    };
    assert_eq!(
        write_zip_central_directory(&mut Vec::new(), &[uncomp_overflow], 0, false)
            .unwrap_err()
            .kind(),
        ErrorKind::InvalidData
    );

    let offset_overflow = ZipCentralEntry {
        name: b"a.bin".to_vec(),
        method: 0,
        crc32: 0,
        comp_size: 10,
        uncomp_size: 10,
        local_header_offset: over_4gib,
    };
    assert_eq!(
        write_zip_central_directory(&mut Vec::new(), &[offset_overflow], 0, false)
            .unwrap_err()
            .kind(),
        ErrorKind::InvalidData
    );

    let name_overflow = ZipCentralEntry {
        name: vec![b'x'; usize::from(u16::MAX) + 1],
        method: 0,
        crc32: 0,
        comp_size: 10,
        uncomp_size: 10,
        local_header_offset: 0,
    };
    assert_eq!(
        write_zip_central_directory(&mut Vec::new(), &[name_overflow], 0, false)
            .unwrap_err()
            .kind(),
        ErrorKind::InvalidData
    );
}

#[test]
fn test_zip32_and_zip64_eocd_boundaries_and_empty_archives() {
    let over_4gib = u64::from(u32::MAX) + 1;
    let over_64k = usize::from(u16::MAX) + 5;

    // Empty central directory produces exact 22-byte ZIP32 EOCD and 98-byte ZIP64 EOCD stack.
    let mut empty32 = Vec::new();
    write_zip_central_directory(&mut empty32, &[], 0, false).unwrap();
    assert_eq!(empty32.len(), 22);
    assert_eq!(&empty32[0..4], &EOCD_SIG.to_le_bytes());
    assert_eq!(&empty32[8..10], &0u16.to_le_bytes());

    let mut empty64 = Vec::new();
    write_zip_central_directory(&mut empty64, &[], 0, true).unwrap();
    assert_eq!(empty64.len(), 56 + 20 + 22);
    assert_eq!(&empty64[0..4], &ZIP64_EOCD_SIG.to_le_bytes());
    assert_eq!(&empty64[56..60], &ZIP64_EOCD_LOCATOR_SIG.to_le_bytes());
    assert_eq!(&empty64[76..80], &EOCD_SIG.to_le_bytes());

    // ZIP32 EOCD rejects entry count, cd_size, and cd_offset overflows.
    assert_eq!(
        write_zip32_eocd(&mut Vec::new(), over_64k, 0, 0)
            .unwrap_err()
            .kind(),
        ErrorKind::InvalidData
    );
    assert_eq!(
        write_zip32_eocd(&mut Vec::new(), 1, over_4gib, 0)
            .unwrap_err()
            .kind(),
        ErrorKind::InvalidData
    );
    assert_eq!(
        write_zip32_eocd(&mut Vec::new(), 1, 100, over_4gib)
            .unwrap_err()
            .kind(),
        ErrorKind::InvalidData
    );

    // ZIP64 EOCD preserves full 64-bit entry count while clamping trailing ZIP32 EOCD count to u16::MAX.
    let mut eocd64 = Vec::new();
    write_zip64_eocd(&mut eocd64, over_64k, 128, over_4gib).unwrap();
    assert_eq!(eocd64.len(), 56 + 20 + 22);
    assert_eq!(&eocd64[24..32], &(over_64k as u64).to_le_bytes());
    assert_eq!(&eocd64[32..40], &(over_64k as u64).to_le_bytes());
    assert_eq!(&eocd64[40..48], &128u64.to_le_bytes());
    assert_eq!(&eocd64[48..56], &over_4gib.to_le_bytes());
    assert_eq!(&eocd64[84..86], &u16::MAX.to_le_bytes());
    assert_eq!(&eocd64[86..88], &u16::MAX.to_le_bytes());

    assert_eq!(
        write_zip64_eocd(&mut Vec::new(), 1, 128, u64::MAX)
            .unwrap_err()
            .kind(),
        ErrorKind::InvalidData
    );
}
