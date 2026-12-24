//! Pure Windows reparse point choice for the file content open rule of issue #458.

pub(crate) const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ReparseOpen {
    Refuse,
    ReadFirst,
    OpenAgain,
}

pub(crate) fn choose_reparse_open(is_reparse_point: bool, is_name_surrogate: bool) -> ReparseOpen {
    if !is_reparse_point {
        ReparseOpen::ReadFirst
    } else if is_name_surrogate {
        ReparseOpen::Refuse
    } else {
        ReparseOpen::OpenAgain
    }
}

#[cfg(test)]
mod tests {
    use super::{ReparseOpen, choose_reparse_open};

    #[test]
    fn r1_3_reparse_rule_reads_a_normal_file_first() {
        assert_eq!(choose_reparse_open(false, false), ReparseOpen::ReadFirst);
    }

    #[test]
    fn r1_3_reparse_rule_refuses_a_symbolic_link() {
        assert_eq!(choose_reparse_open(true, true), ReparseOpen::Refuse);
    }

    #[test]
    fn r1_3_reparse_rule_refuses_a_junction() {
        assert_eq!(choose_reparse_open(true, true), ReparseOpen::Refuse);
    }

    #[test]
    fn r1_3_reparse_rule_opens_a_cloud_file_again() {
        assert_eq!(choose_reparse_open(true, false), ReparseOpen::OpenAgain);
    }
}
