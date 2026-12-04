#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Span {
    pub start: usize,
    pub end: usize,
}

impl Span {
    pub const fn new(start: usize, end: usize) -> Self {
        Self { start, end }
    }

    pub fn merge(self, other: Self) -> Self {
        Self {
            start: self.start.min(other.start),
            end: self.end.max(other.end),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LineIndex {
    starts: Vec<usize>,
}

impl LineIndex {
    pub fn build(src: &str) -> Self {
        let mut starts = vec![0];
        for (idx, b) in src.bytes().enumerate() {
            if b == b'\n' {
                starts.push(idx + 1);
            }
        }
        Self { starts }
    }

    /// Returns 1-based line number for a byte offset.
    pub fn line_of(&self, byte_offset: usize) -> usize {
        self.starts.partition_point(|&s| s <= byte_offset).max(1)
    }

    pub fn line_count(&self) -> usize {
        self.starts.len()
    }
}
