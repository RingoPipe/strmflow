mod encoder;
mod header;
mod producer;

pub(super) use producer::produce_zip_archive;

#[cfg(test)]
pub(super) use encoder::{run_zip_encoder_blocking, ZipEncoderMsg};
#[cfg(test)]
pub(super) use header::{
    write_zip_central_directory, write_zip_data_descriptor, write_zip_local_header, ZipCentralEntry,
};
