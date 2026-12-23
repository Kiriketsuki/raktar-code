//! Source normalization so table rows keep cells past the header count.

/// Pad table headers and delimiter rows to the widest row in the table.
pub fn pad_table_headers(input: &str) -> String {
    let mut lines: Vec<String> = input.split_inclusive('\n').map(str::to_string).collect();
    let mut fence = None;
    let mut index = 0usize;
    while index < lines.len() {
        let Some(line) = lines.get(index) else {
            break;
        };
        if fence_line(line, &mut fence) {
            index += 1;
            continue;
        }
        if let Some(columns) = table_start(&lines, index) {
            let mut max = columns;
            let mut end = index + 2;
            while let Some(body) = lines.get(end) {
                if !is_body_line(body) {
                    break;
                }
                max = max.max(cell_count(body));
                end += 1;
            }
            if max > columns {
                let extra = max - columns;
                let header = append_cells(line, extra, "  ");
                if let Some(slot) = lines.get_mut(index) {
                    *slot = header;
                }
                if let Some(delimiter) = lines.get(index + 1) {
                    let next = append_cells(delimiter, extra, " --- ");
                    if let Some(slot) = lines.get_mut(index + 1) {
                        *slot = next;
                    }
                }
            }
            index = end;
            continue;
        }
        index += 1;
    }
    lines.concat()
}

fn fence_line(line: &str, fence: &mut Option<(char, usize)>) -> bool {
    let trimmed = line.trim_start();
    let marker = match trimmed.chars().next() {
        Some('`') => '`',
        Some('~') => '~',
        _ => return fence.is_some(),
    };
    let count = trimmed.chars().take_while(|value| *value == marker).count();
    if count < 3 {
        return fence.is_some();
    }
    match fence {
        Some((open, length)) => {
            if *open == marker && count >= *length {
                *fence = None;
            }
            true
        }
        None => {
            *fence = Some((marker, count));
            true
        }
    }
}

fn table_start(lines: &[String], index: usize) -> Option<usize> {
    let header = lines.get(index)?;
    if !header.contains('|') {
        return None;
    }
    let columns = delimiter_columns(lines.get(index + 1)?)?;
    if columns > 0 && cell_count(header) == columns {
        Some(columns)
    } else {
        None
    }
}

fn delimiter_columns(line: &str) -> Option<usize> {
    let text = line.trim_end_matches(['\r', '\n']);
    if !text.contains('|') {
        return None;
    }
    let cells = split_cells(text);
    if cells.is_empty() || !cells.iter().all(|cell| is_delimiter_cell(cell)) {
        return None;
    }
    Some(cells.len())
}

fn is_delimiter_cell(cell: &str) -> bool {
    let text = cell.trim();
    let core = text.strip_prefix(':').unwrap_or(text);
    let core = core.strip_suffix(':').unwrap_or(core);
    !core.is_empty() && core.bytes().all(|byte| byte == b'-')
}

fn split_cells(line: &str) -> Vec<&str> {
    let text = line.trim_end_matches(['\r', '\n']).trim();
    let text = text.strip_prefix('|').unwrap_or(text);
    let text = text.strip_suffix('|').unwrap_or(text);
    if text.is_empty() {
        Vec::new()
    } else {
        text.split('|').collect()
    }
}

fn cell_count(line: &str) -> usize {
    split_cells(line).len()
}

fn is_body_line(line: &str) -> bool {
    let text = line.trim();
    !text.is_empty() && text.contains('|') && !looks_like_interrupt(text)
}

fn looks_like_interrupt(text: &str) -> bool {
    text.starts_with('#')
        || text.starts_with('>')
        || text.starts_with("- ")
        || text.starts_with("* ")
        || text.starts_with("+ ")
        || text.starts_with("```")
        || text.starts_with("~~~")
        || ordered_marker(text)
}

fn ordered_marker(text: &str) -> bool {
    let Some((head, _)) = text.split_once(' ') else {
        return false;
    };
    let Some(number) = head.strip_suffix('.') else {
        return false;
    };
    !number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit())
}

fn append_cells(line: &str, count: usize, cell: &str) -> String {
    let (body, ending) = split_ending(line);
    let mut result = body.trim_end().to_string();
    if !result.ends_with('|') {
        result.push_str(" |");
    }
    for _ in 0..count {
        result.push_str(cell);
        result.push('|');
    }
    result.push_str(ending);
    result
}

fn split_ending(line: &str) -> (&str, &str) {
    if let Some(body) = line.strip_suffix("\r\n") {
        (body, "\r\n")
    } else if let Some(body) = line.strip_suffix('\n') {
        (body, "\n")
    } else {
        (line, "")
    }
}
