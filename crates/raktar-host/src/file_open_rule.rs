//! Pure Windows reparse point choice for the file content open rule of issue #458.

pub(crate) const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
pub(crate) const IO_REPARSE_TAG_MOUNT_POINT: u32 = 0xA000_0003;
pub(crate) const IO_REPARSE_TAG_SYMLINK: u32 = 0xA000_000C;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ReparseOpen {
    Refuse,
    ReadFirst,
    OpenAgain,
}

pub(crate) fn choose_reparse_open(attributes: u32, reparse_tag: u32) -> ReparseOpen {
    if attributes & FILE_ATTRIBUTE_REPARSE_POINT == 0 {
        return ReparseOpen::ReadFirst;
    }
    match reparse_tag {
        IO_REPARSE_TAG_SYMLINK | IO_REPARSE_TAG_MOUNT_POINT => ReparseOpen::Refuse,
        _ => ReparseOpen::OpenAgain,
    }
}

#[cfg(test)]
mod tests {
    use super::{
        FILE_ATTRIBUTE_REPARSE_POINT, IO_REPARSE_TAG_MOUNT_POINT, IO_REPARSE_TAG_SYMLINK,
        ReparseOpen, choose_reparse_open,
    };

    const FILE_ATTRIBUTE_ARCHIVE: u32 = 0x0020;
    const FILE_ATTRIBUTE_DIRECTORY: u32 = 0x0010;
    const IO_REPARSE_TAG_CLOUD: u32 = 0x9000_001A;

    #[test]
    fn r1_3_reparse_rule_reads_a_normal_file_first() {
        assert_eq!(
            choose_reparse_open(FILE_ATTRIBUTE_ARCHIVE, 0),
            ReparseOpen::ReadFirst
        );
        assert_eq!(
            choose_reparse_open(FILE_ATTRIBUTE_ARCHIVE, IO_REPARSE_TAG_SYMLINK),
            ReparseOpen::ReadFirst
        );
    }

    #[test]
    fn r1_3_reparse_rule_refuses_a_symbolic_link() {
        let attributes = FILE_ATTRIBUTE_ARCHIVE | FILE_ATTRIBUTE_REPARSE_POINT;
        assert_eq!(
            choose_reparse_open(attributes, IO_REPARSE_TAG_SYMLINK),
            ReparseOpen::Refuse
        );
    }

    #[test]
    fn r1_3_reparse_rule_refuses_a_junction() {
        let attributes = FILE_ATTRIBUTE_DIRECTORY | FILE_ATTRIBUTE_REPARSE_POINT;
        assert_eq!(
            choose_reparse_open(attributes, IO_REPARSE_TAG_MOUNT_POINT),
            ReparseOpen::Refuse
        );
    }

    #[test]
    fn r1_3_reparse_rule_opens_a_cloud_file_again() {
        let attributes = FILE_ATTRIBUTE_ARCHIVE | FILE_ATTRIBUTE_REPARSE_POINT;
        assert_eq!(
            choose_reparse_open(attributes, IO_REPARSE_TAG_CLOUD),
            ReparseOpen::OpenAgain
        );
    }
}
