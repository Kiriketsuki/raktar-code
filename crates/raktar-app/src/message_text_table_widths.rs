//! Pure column width choice for message tables.

/// Pick one width for each column from measured cell widths.
pub fn column_widths(rows: &[Vec<f32>], extra: f32) -> Vec<f32> {
    let columns = rows.iter().map(Vec::len).max().unwrap_or(0);
    let mut widths = vec![0.0f32; columns];
    for row in rows {
        for (index, width) in row.iter().enumerate() {
            let width = if width.is_finite() { *width } else { 0.0 };
            widths[index] = widths[index].max(width);
        }
    }
    widths
        .into_iter()
        .map(|width| width.max(0.0) + extra)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn column_widths_take_the_widest_cell_of_each_column() {
        let widths = column_widths(&[vec![10.0, 30.0], vec![40.0, 20.0]], 4.0);
        assert_eq!(widths, vec![44.0, 34.0]);
    }

    #[test]
    fn column_widths_keep_extra_columns_and_empty_cells() {
        let widths = column_widths(&[vec![10.0], vec![20.0, 30.0, 5.0]], 2.0);
        assert_eq!(widths, vec![22.0, 32.0, 7.0]);
        assert!(column_widths(&[], 2.0).is_empty());
    }
}
