mod central;
mod eocd;
mod format;
mod local;

#[cfg(test)]
mod tests;

pub(in crate::filemanager::download) struct ZipCentralEntry {
    pub(in crate::filemanager::download) name: Vec<u8>,
    pub(in crate::filemanager::download) method: u16,
    pub(in crate::filemanager::download) crc32: u32,
    pub(in crate::filemanager::download) comp_size: u64,
    pub(in crate::filemanager::download) uncomp_size: u64,
    pub(in crate::filemanager::download) local_header_offset: u64,
}

pub(in crate::filemanager::download) use central::write_zip_central_directory;
pub(in crate::filemanager::download) use local::{
    write_zip_data_descriptor, write_zip_local_header,
};
