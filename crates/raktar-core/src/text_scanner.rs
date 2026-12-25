const FENCE_MIN_MARKERS: usize = 3;
const MAX_HEADING_HASHES: usize = 6;
const BOLD_MARKER_BYTE: u8 = b'*';
const BOLD_ALTERNATE_MARKER_BYTE: u8 = b'_';
const BOLD_MARKER_LEN: u8 = 2;
const BOLD_INNER_AND_CLOSE_LEN: u8 = 3;

fn is_inline_space(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t')
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Fence {
    marker: u8,
    length: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct BlockScanner {
    position: usize,
    line_start: usize,
    boundary: Option<usize>,
    fence: Option<Fence>,
    pending_heading: bool,
    started: bool,
    line: LineScanner,
    bytes_scanned: u64,
}

impl BlockScanner {
    pub(crate) fn bytes_scanned(&self) -> u64 {
        self.bytes_scanned
    }

    pub(crate) fn reset_and_scan(&mut self, bytes: &[u8]) {
        let bytes_scanned = self.bytes_scanned;
        *self = Self {
            bytes_scanned,
            ..Self::default()
        };
        self.push_bytes(bytes);
    }

    pub(crate) fn push_bytes(&mut self, bytes: &[u8]) {
        let count = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
        self.bytes_scanned = self.bytes_scanned.saturating_add(count);
        for &byte in bytes {
            self.feed_byte(byte);
        }
    }

    fn feed_byte(&mut self, byte: u8) {
        if byte == b'\n' {
            self.line.pending_cr = false;
            self.position = self.position.saturating_add(1);
            self.finish_line();
            return;
        }
        if byte == b'\r' {
            if self.line.pending_cr {
                self.line.feed(b'\r');
            }
            self.line.pending_cr = true;
            self.position = self.position.saturating_add(1);
            return;
        }
        if self.line.pending_cr {
            self.line.pending_cr = false;
            self.line.feed(b'\r');
        }
        self.line.feed(byte);
        self.position = self.position.saturating_add(1);
    }

    fn finish_line(&mut self) {
        let line_start = self.line_start;
        let line_end = self.position;
        if self.fence.is_some() {
            if self.line.fence_close.is_closing() {
                self.boundary = Some(line_end);
                self.fence = None;
            }
            self.pending_heading = false;
        } else if let Some(open_fence) = self.line.fence_open.opens_fence() {
            self.fence = Some(open_fence);
            self.pending_heading = false;
        } else {
            let blank = self.line.blank;
            let heading = self.line.heading.is_heading();
            let heading_like = heading || self.line.is_bold();
            if self.started && !self.pending_heading {
                if heading || self.line.list.is_list_item() {
                    self.boundary = Some(line_start);
                }
                if blank {
                    self.boundary = Some(line_end);
                }
            }
            if !blank {
                self.pending_heading = heading_like;
            }
        }
        self.line_start = line_end;
        self.started = true;
        self.line = LineScanner::for_fence(self.fence);
    }

    pub(crate) fn effective_boundary(&self) -> Option<usize> {
        if self.position > self.line_start
            && self.fence.is_none()
            && self.line.fence_open.opens_fence().is_none()
            && self.started
            && !self.pending_heading
            && (self.line.heading.is_heading() || self.line.list.is_list_item())
        {
            return Some(self.line_start);
        }
        self.boundary
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct LineScanner {
    pending_cr: bool,
    blank: bool,
    heading: HeadingState,
    list: ListState,
    bold_star: BoldState,
    bold_under: BoldState,
    fence_open: FenceOpenState,
    fence_close: FenceCloseState,
}

impl Default for LineScanner {
    fn default() -> Self {
        Self::for_fence(None)
    }
}

impl LineScanner {
    fn for_fence(fence: Option<Fence>) -> Self {
        Self {
            pending_cr: false,
            blank: true,
            heading: HeadingState::default(),
            list: ListState::default(),
            bold_star: BoldState::default(),
            bold_under: BoldState::default(),
            fence_open: FenceOpenState::default(),
            fence_close: FenceCloseState::for_fence(fence),
        }
    }

    fn feed(&mut self, byte: u8) {
        if !is_inline_space(byte) {
            self.blank = false;
        }
        self.heading = self.heading.feed(byte);
        self.list = self.list.feed(byte);
        self.bold_star = self.bold_star.feed(BOLD_MARKER_BYTE, byte);
        self.bold_under = self.bold_under.feed(BOLD_ALTERNATE_MARKER_BYTE, byte);
        self.fence_open = self.fence_open.feed(byte);
        self.fence_close = self.fence_close.feed(byte);
    }

    fn is_bold(self) -> bool {
        self.bold_star.is_bold() || self.bold_under.is_bold()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum HeadingState {
    #[default]
    Start,
    Hashes(usize),
    Yes,
    No,
}

impl HeadingState {
    fn feed(self, byte: u8) -> Self {
        match self {
            Self::Start => {
                if byte == b'#' {
                    Self::Hashes(1)
                } else {
                    Self::No
                }
            }
            Self::Hashes(count) => match byte {
                b'#' if count < MAX_HEADING_HASHES => Self::Hashes(count.saturating_add(1)),
                b' ' | b'\t' => Self::Yes,
                _ => Self::No,
            },
            Self::Yes => Self::Yes,
            Self::No => Self::No,
        }
    }

    fn is_heading(self) -> bool {
        matches!(self, Self::Hashes(_) | Self::Yes)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum ListState {
    #[default]
    LeadingSpace,
    Digits,
    AfterMarker,
    Yes,
    No,
}

impl ListState {
    fn feed(self, byte: u8) -> Self {
        match self {
            Self::LeadingSpace => match byte {
                b' ' | b'\t' => Self::LeadingSpace,
                b'-' | b'*' | b'+' => Self::AfterMarker,
                value if value.is_ascii_digit() => Self::Digits,
                _ => Self::No,
            },
            Self::Digits => match byte {
                value if value.is_ascii_digit() => Self::Digits,
                b'.' | b')' => Self::AfterMarker,
                _ => Self::No,
            },
            Self::AfterMarker => {
                if is_inline_space(byte) {
                    Self::Yes
                } else {
                    Self::No
                }
            }
            Self::Yes => Self::Yes,
            Self::No => Self::No,
        }
    }

    fn is_list_item(self) -> bool {
        matches!(self, Self::AfterMarker | Self::Yes)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum BoldState {
    #[default]
    LeadingSpace,
    OpenOne,
    Inner {
        has_byte: bool,
        trailing_markers: u8,
    },
    AfterCloseSpace,
    AfterColon,
    No,
}

impl BoldState {
    fn feed(self, marker: u8, byte: u8) -> Self {
        match self {
            Self::LeadingSpace => match byte {
                b' ' | b'\t' => Self::LeadingSpace,
                value if value == marker => Self::OpenOne,
                _ => Self::No,
            },
            Self::OpenOne => {
                if byte == marker {
                    Self::Inner {
                        has_byte: false,
                        trailing_markers: 0,
                    }
                } else {
                    Self::No
                }
            }
            Self::Inner {
                has_byte,
                trailing_markers,
            } => Self::feed_inner(marker, byte, has_byte, trailing_markers),
            Self::AfterCloseSpace => match byte {
                b' ' | b'\t' => Self::AfterCloseSpace,
                b':' => Self::AfterColon,
                _ => Self::No,
            },
            Self::AfterColon => {
                if is_inline_space(byte) {
                    Self::AfterColon
                } else {
                    Self::No
                }
            }
            Self::No => Self::No,
        }
    }

    fn feed_inner(marker: u8, byte: u8, has_byte: bool, trailing_markers: u8) -> Self {
        if trailing_markers < BOLD_MARKER_LEN {
            return if byte == marker {
                Self::Inner {
                    has_byte,
                    trailing_markers: trailing_markers.saturating_add(1),
                }
            } else {
                Self::Inner {
                    has_byte: true,
                    trailing_markers: 0,
                }
            };
        }
        if trailing_markers == BOLD_MARKER_LEN && byte == marker {
            return Self::Inner {
                has_byte,
                trailing_markers: BOLD_INNER_AND_CLOSE_LEN,
            };
        }
        let closed = (trailing_markers == BOLD_MARKER_LEN && has_byte)
            || trailing_markers == BOLD_INNER_AND_CLOSE_LEN;
        if !closed {
            return Self::No;
        }
        match byte {
            b' ' | b'\t' => Self::AfterCloseSpace,
            b':' => Self::AfterColon,
            _ => Self::No,
        }
    }

    fn is_bold(self) -> bool {
        match self {
            Self::Inner {
                has_byte,
                trailing_markers,
            } => {
                (trailing_markers == BOLD_MARKER_LEN && has_byte)
                    || trailing_markers == BOLD_INNER_AND_CLOSE_LEN
            }
            Self::AfterCloseSpace | Self::AfterColon => true,
            Self::LeadingSpace | Self::OpenOne | Self::No => false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum FenceOpenState {
    #[default]
    LeadingSpace,
    Markers {
        marker: u8,
        length: usize,
    },
    Info(Fence),
    No,
}

impl FenceOpenState {
    fn feed(self, byte: u8) -> Self {
        match self {
            Self::LeadingSpace => match byte {
                b' ' | b'\t' => Self::LeadingSpace,
                b'`' | b'~' => Self::Markers {
                    marker: byte,
                    length: 1,
                },
                _ => Self::No,
            },
            Self::Markers { marker, length } => {
                if byte == marker {
                    Self::Markers {
                        marker,
                        length: length.saturating_add(1),
                    }
                } else if length < FENCE_MIN_MARKERS {
                    Self::No
                } else {
                    Self::Info(Fence { marker, length })
                }
            }
            Self::Info(fence) => {
                if fence.marker == b'`' && byte == b'`' {
                    Self::No
                } else {
                    Self::Info(fence)
                }
            }
            Self::No => Self::No,
        }
    }

    fn opens_fence(self) -> Option<Fence> {
        match self {
            Self::Markers { marker, length } if length >= FENCE_MIN_MARKERS => {
                Some(Fence { marker, length })
            }
            Self::Info(fence) => Some(fence),
            Self::LeadingSpace | Self::Markers { .. } | Self::No => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum FenceCloseState {
    #[default]
    Inactive,
    LeadingSpace(Fence),
    Markers {
        fence: Fence,
        count: usize,
    },
    TrailingSpace,
    No,
}

impl FenceCloseState {
    fn for_fence(fence: Option<Fence>) -> Self {
        match fence {
            Some(open_fence) => Self::LeadingSpace(open_fence),
            None => Self::Inactive,
        }
    }

    fn feed(self, byte: u8) -> Self {
        match self {
            Self::Inactive => Self::Inactive,
            Self::LeadingSpace(fence) => match byte {
                b' ' | b'\t' => Self::LeadingSpace(fence),
                value if value == fence.marker => Self::Markers { fence, count: 1 },
                _ => Self::No,
            },
            Self::Markers { fence, count } => {
                if byte == fence.marker {
                    Self::Markers {
                        fence,
                        count: count.saturating_add(1),
                    }
                } else if count >= fence.length && is_inline_space(byte) {
                    Self::TrailingSpace
                } else {
                    Self::No
                }
            }
            Self::TrailingSpace => {
                if is_inline_space(byte) {
                    Self::TrailingSpace
                } else {
                    Self::No
                }
            }
            Self::No => Self::No,
        }
    }

    fn is_closing(self) -> bool {
        match self {
            Self::Markers { fence, count } => count >= fence.length,
            Self::TrailingSpace => true,
            Self::Inactive | Self::LeadingSpace(_) | Self::No => false,
        }
    }
}
