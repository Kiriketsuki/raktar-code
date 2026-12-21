use std::io::BufRead;

pub(crate) const MAX_LINE_BYTES: usize = 8 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LineReadError {
    TooLarge,
    ReadFailed,
}

pub(crate) fn read_bounded_line<R: BufRead>(
    reader: &mut R,
    limit: usize,
) -> Result<Vec<u8>, LineReadError> {
    let mut line = Vec::new();
    loop {
        let available = reader.fill_buf().map_err(|_| LineReadError::ReadFailed)?;
        if available.is_empty() {
            break;
        }
        if let Some(newline) = available.iter().position(|byte| *byte == b'\n') {
            let take = newline + 1;
            append_bounded(&mut line, available, take, limit)?;
            reader.consume(take);
            break;
        }
        let take = available.len();
        append_bounded(&mut line, available, take, limit)?;
        reader.consume(take);
    }
    Ok(line)
}

fn append_bounded(
    line: &mut Vec<u8>,
    source: &[u8],
    take: usize,
    limit: usize,
) -> Result<(), LineReadError> {
    if line.len().saturating_add(take) > limit {
        return Err(LineReadError::TooLarge);
    }
    let piece = source
        .get(..take)
        .ok_or(LineReadError::ReadFailed)?
        .to_vec();
    line.extend_from_slice(&piece);
    Ok(())
}
