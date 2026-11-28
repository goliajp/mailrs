//! The id a message goes by when it carries no `Message-ID` header.

pub(crate) use mailrs_intake::headers::message_id_or_file_id;

/// Read only the header prefix used by the delivery index to identify a message.
pub(crate) fn read(path: &std::path::Path, blob_ref: &str) -> std::io::Result<String> {
    use std::io::Read;
    let mut head = Vec::new();
    std::fs::File::open(path)?
        .take(16 * 1024)
        .read_to_end(&mut head)?;
    Ok(message_id_or_file_id(
        mailrs_intake::headers::message_id_of(&head),
        blob_ref,
    ))
}
