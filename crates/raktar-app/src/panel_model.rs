pub(crate) trait PanelModel: Default + 'static {
    type Entry;

    fn load(entries: Vec<Self::Entry>, selected: Option<usize>) -> Self;

    fn entries(&self) -> &[Self::Entry];

    fn active_index(&self) -> Option<usize>;

    fn move_down(self) -> Self;

    fn move_up(self) -> Self;

    fn select_at(&self, index: usize) -> Option<usize>;

    fn label(entry: &Self::Entry) -> &str;

    fn enabled(entry: &Self::Entry) -> bool;

    fn destructive(_entry: &Self::Entry) -> bool {
        false
    }

    fn disabled_reason(_entry: &Self::Entry) -> Option<&str> {
        None
    }
}

pub(crate) fn step<E>(
    entries: &[E],
    active: Option<usize>,
    forward: bool,
    enabled: impl Fn(&E) -> bool,
) -> Option<usize> {
    match active {
        Some(index) if forward => {
            next_enabled(entries, index.saturating_add(1), &enabled).or(Some(index))
        }
        Some(index) => prev_enabled(entries, index, &enabled).or(Some(index)),
        None if forward => next_enabled(entries, 0, &enabled),
        None => prev_enabled(entries, entries.len(), &enabled),
    }
}

pub(crate) fn select_at<E>(
    entries: &[E],
    index: usize,
    enabled: impl Fn(&E) -> bool,
) -> Option<usize> {
    entries
        .get(index)
        .filter(|entry| enabled(entry))
        .map(|_| index)
}

fn next_enabled<E>(entries: &[E], start: usize, enabled: &impl Fn(&E) -> bool) -> Option<usize> {
    (start..entries.len()).find(|index| entries.get(*index).is_some_and(enabled))
}

fn prev_enabled<E>(entries: &[E], end: usize, enabled: &impl Fn(&E) -> bool) -> Option<usize> {
    (0..end)
        .rev()
        .find(|index| entries.get(*index).is_some_and(enabled))
}
